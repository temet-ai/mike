use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::Decide;
use super::author::{Authorship, blob_text};
use super::author_asked;
use super::author_evidence;
use super::author_history;
use super::author_jev::{self, Facts, Verdict};
use super::git::Git;
use super::naming::{AuthorFacts, around, look};
use super::record::Unnamed;
use super::waiting::{Waiting, bursts};
use crate::change_record::ShellRun;
use crate::llm::decisions::point::Decider;
use crate::mike_state::InForce;
use crate::store::persistence::change_record::asked_changes::ReadUpTo;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const EVERY: Duration = Duration::from_secs(15);
const MOST_BETWEEN: Duration = Duration::from_secs(300);
const FORGET_EVERY_HOURS: i64 = 1;
const SWEEP_EVERY_HOURS: i64 = 1;
const READ_AGAIN_EVERY_HOURS: i64 = 24;

#[derive(Debug, Clone)]
pub struct Open {
    pub unnamed: Unnamed,
    pub who: Authorship,
    pub facts: AuthorFacts,
}

#[derive(Debug)]
pub struct Subject {
    pub facts: AuthorFacts,
    pub changes: Vec<(Unnamed, Authorship)>,
}

#[derive(Debug)]
pub struct Group {
    pub candidates: Vec<i64>,
    pub runs: Arc<Vec<ShellRun>>,
    pub subjects: Vec<Subject>,
}

pub fn groups(open: Vec<Open>) -> Vec<Group> {
    let mut all: Vec<Group> = Vec::new();
    for Open {
        unnamed,
        who,
        facts,
    } in open
    {
        let same = all
            .iter()
            .position(|group| group.candidates == facts.candidates && group.runs == facts.runs);
        let at = same.unwrap_or_else(|| {
            all.push(Group {
                candidates: facts.candidates.clone(),
                runs: facts.runs.clone(),
                subjects: Vec::new(),
            });
            all.len() - 1
        });
        let subjects = &mut all[at].subjects;
        match subjects
            .iter_mut()
            .find(|subject| subject.facts.path == facts.path)
        {
            Some(subject) => subject.changes.push((unnamed, who)),
            None => subjects.push(Subject {
                facts,
                changes: vec![(unnamed, who)],
            }),
        }
    }
    all
}

pub fn pause(failures: u32) -> Duration {
    EVERY
        .saturating_mul(1u32 << failures.min(10))
        .min(MOST_BETWEEN)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Through,
    NoModel,
}

pub struct Asker {
    persist: PersistHandle,
    decide: Decide,
    forgot_at: Option<DateTime<Utc>>,
    past_is_read: bool,
    asked_read_up_to: Option<ReadUpTo>,
    recent: author_history::Recent,
    swept_at: Option<DateTime<Utc>>,
    read_again_at: Option<DateTime<Utc>>,
}

impl Asker {
    pub fn new(persist: PersistHandle, decide: Decide) -> Self {
        Self {
            persist,
            decide,
            forgot_at: None,
            past_is_read: false,
            asked_read_up_to: None,
            recent: author_history::Recent::default(),
            swept_at: None,
            read_again_at: None,
        }
    }

    pub async fn run(mut self, toggles: InForce, shutdown: CancellationToken) {
        let mut failures = 0;
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(pause(failures)) => {}
            }
            if !toggles.toggles().change_record {
                continue;
            }
            let went_through = tokio::select! {
                () = shutdown.cancelled() => return,
                went_through = self.went_through() => went_through,
            };
            failures = if went_through { 0 } else { failures + 1 };
        }
    }

    async fn went_through(&mut self) -> bool {
        match self.pass(Utc::now()).await {
            Ok(pass) => pass == Pass::Through,
            Err(err) => {
                tracing::warn!(error = %err, "change record: the changes waiting for an author could not be read");
                false
            }
        }
    }

    pub async fn pass(&mut self, now: DateTime<Utc>) -> Result<Pass, PersistError> {
        let Some(machine) = self.persist.host_machine() else {
            return Ok(Pass::Through);
        };
        self.once_an_hour(machine, now).await?;
        let decider = (self.decide)();
        let began = Instant::now();
        let rows = self
            .persist
            .fleet()
            .changes_to_ask_about(machine, now)
            .await?;
        for waiting in bursts(&rows) {
            let now = now + chrono::Duration::from_std(began.elapsed()).unwrap_or_default();
            match self.settle_burst(decider.as_ref(), &waiting, now).await {
                Ok(Pass::Through) => {}
                Ok(Pass::NoModel) => return Ok(Pass::NoModel),
                Err(err) => self.try_later(&waiting, &err, now).await?,
            }
        }
        if rows.is_empty() {
            self.sweep(machine, now).await;
            if decider.is_some() && !self.past_is_read {
                self.learn(machine, now).await;
            }
        }
        Ok(Pass::Through)
    }

    async fn once_an_hour(
        &mut self,
        machine: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(), PersistError> {
        let every = chrono::Duration::hours(FORGET_EVERY_HOURS);
        if self.forgot_at.is_none_or(|at| now - at >= every) {
            self.persist
                .fleet()
                .forget_author_questions(machine, now)
                .await?;
            author_evidence::confirm_named(&self.persist).await?;
            self.forgot_at = Some(now);
        }
        Ok(())
    }

    async fn sweep(&mut self, machine: Uuid, now: DateTime<Utc>) {
        let every = chrono::Duration::hours(SWEEP_EVERY_HOURS);
        if self.swept_at.is_some_and(|at| now - at < every) {
            return;
        }
        let again = chrono::Duration::hours(READ_AGAIN_EVERY_HOURS);
        if self.read_again_at.is_none_or(|at| now - at >= again) {
            self.asked_read_up_to = None;
            self.recent = author_history::Recent::default();
            self.read_again_at = Some(now);
        }
        match self.sweep_a_page(machine, now).await {
            Ok(false) => {}
            Ok(true) => self.swept_at = Some(now),
            Err(error) => {
                self.swept_at = Some(now);
                tracing::warn!(%error, "change record: settled changes could not be learnt from");
            }
        }
    }

    async fn sweep_a_page(
        &mut self,
        machine: Uuid,
        now: DateTime<Utc>,
    ) -> Result<bool, PersistError> {
        let from = self
            .asked_read_up_to
            .unwrap_or_else(|| author_asked::start(now));
        let next = author_asked::learn_from_asked(&self.persist, machine, from, now).await?;
        if next.is_some() {
            self.asked_read_up_to = next;
            return Ok(false);
        }
        author_history::learn_from_recent(&self.persist, &mut self.recent, now).await
    }

    async fn try_later(
        &self,
        waiting: &Waiting,
        err: &PersistError,
        now: DateTime<Utc>,
    ) -> Result<(), PersistError> {
        tracing::warn!(root = %waiting.checkout, error = %err, "change record: a waiting change could not be settled");
        let ids: Vec<i64> = waiting.burst.changes.iter().map(|c| c.id).collect();
        self.persist.fleet().ask_author_later(&ids, true, now).await
    }

    async fn learn(&mut self, machine: Uuid, now: DateTime<Utc>) {
        let read = author_history::learn_from_past(&self.persist, machine, now)
            .await
            .inspect_err(|error| {
                tracing::warn!(%error, "change record: past changes could not be learnt from");
            });
        let Ok(kept) = read else {
            return;
        };
        self.past_is_read = kept.is_none();
        if let Some(kept) = kept {
            tracing::debug!(
                kept,
                "change record: past changes with a proven author kept"
            );
        }
    }

    async fn settle_burst(
        &self,
        decider: Option<&Decider>,
        waiting: &Waiting,
        now: DateTime<Utc>,
    ) -> Result<Pass, PersistError> {
        let git = Git::new(waiting.checkout.clone());
        let open = self
            .settled_by_code(&git, waiting, decider.is_some(), now)
            .await?;
        let Some(decider) = decider else {
            return Ok(Pass::Through);
        };
        for group in groups(open) {
            for subject in &group.subjects {
                let asked = self.ask(decider, &git, (&group.candidates, subject), now);
                if asked.await? == Pass::NoModel {
                    return Ok(Pass::NoModel);
                }
            }
        }
        Ok(Pass::Through)
    }

    async fn settled_by_code(
        &self,
        git: &Git,
        waiting: &Waiting,
        may_ask: bool,
        now: DateTime<Utc>,
    ) -> Result<Vec<Open>, PersistError> {
        let around = around(&self.persist, git, &waiting.burst).await?;
        let mut open = Vec::new();
        for unnamed in &waiting.burst.changes {
            let look = look(&self.persist, git, unnamed, &waiting.burst, &around).await?;
            match look.ask.filter(|_| may_ask) {
                Some(facts) => open.push(Open {
                    unnamed: unnamed.clone(),
                    who: look.who,
                    facts,
                }),
                None => self.settle(unnamed, &look.who, now).await?,
            }
        }
        Ok(open)
    }

    async fn ask(
        &self,
        decider: &Decider,
        git: &Git,
        (candidates, subject): (&[i64], &Subject),
        now: DateTime<Utc>,
    ) -> Result<Pass, PersistError> {
        let after = blob_text(git, subject.facts.after_sha.as_deref()).await;
        let file = Facts {
            path: &subject.facts.path,
            calls: &subject.facts.calls,
            runs: &subject.facts.runs,
            after: after.as_deref(),
            changed: subject.facts.changed,
        };
        let change = subject.changes.first().map_or(0, |(first, _)| first.id);
        let answered = author_jev::ask(decider, candidates, &file, change).await;
        let mut unanswered = Vec::new();
        for (unnamed, who) in &subject.changes {
            match answered.verdict {
                Verdict::Unanswered if decider.applies() => unanswered.push(unnamed.id),
                Verdict::Named {
                    session,
                    probability,
                } if decider.applies() => {
                    let judged = Authorship::Judged {
                        session,
                        percent: (probability * 100.0).round() as u32,
                    };
                    self.settle(unnamed, &judged, now).await?;
                }
                _ => self.settle(unnamed, who, now).await?,
            }
        }
        self.persist
            .fleet()
            .ask_author_later(&unanswered, !answered.stopped, now)
            .await?;
        Ok(if answered.stopped {
            Pass::NoModel
        } else {
            Pass::Through
        })
    }

    async fn settle(
        &self,
        unnamed: &Unnamed,
        who: &Authorship,
        now: DateTime<Utc>,
    ) -> Result<(), PersistError> {
        let kind = unnamed.change.kind_when(who);
        self.persist
            .fleet()
            .settle_change_author(unnamed.id, who.session(), kind, &who.detail(), now)
            .await
    }
}

#[cfg(test)]
#[path = "asker_tests.rs"]
mod tests;
