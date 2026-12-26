use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio_util::sync::CancellationToken;

use super::Decide;
use super::author::{Authorship, blob_text};
use super::author_jev::{self, FILES_PER_CALL, Facts, Verdict};
use super::author_ref::Moved;
use super::git::Git;
use super::naming::{AuthorFacts, look, shells_of};
use super::record::{Burst, Changed, Unnamed, Windows};
use crate::change_record::{ChangeKind, ShellRun};
use crate::llm::decisions::point::Decider;
use crate::mike_state::InForce;
use crate::store::persistence::change_record::author_questions::AuthorQuestion;
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const EVERY: Duration = Duration::from_secs(15);
const MOST_BETWEEN: Duration = Duration::from_secs(300);
const FORGET_EVERY_HOURS: i64 = 1;

#[derive(Debug)]
pub struct Waiting {
    pub checkout: String,
    pub burst: Burst,
}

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

fn changed(row: AuthorQuestion) -> Option<Changed> {
    let kind = ChangeKind::parse(&row.kind)?;
    let marked: Vec<i64> = row
        .candidates
        .and_then(|candidates| serde_json::from_value(candidates).ok())
        .unwrap_or_default();
    match kind {
        ChangeKind::Edit | ChangeKind::ShellChange => Some(Changed::File {
            path: row.path?,
            before_sha: row.before_sha,
            after_sha: row.after_sha,
        }),
        ChangeKind::Commit => Some(Changed::Ref {
            kind,
            seat: None,
            moved: Moved::Branch(row.branch?),
            marked,
        }),
        ChangeKind::Push => Some(Changed::Ref {
            kind,
            seat: None,
            moved: Moved::Remote { tip: row.pushed? },
            marked,
        }),
        _ => None,
    }
}

pub fn bursts(rows: Vec<AuthorQuestion>) -> Vec<Waiting> {
    let mut all: Vec<Waiting> = Vec::new();
    for row in rows {
        let (id, checkout) = (row.change_event_id, row.checkout.clone());
        let windows = Windows {
            edits_from: row.edits_from,
            shells_from: row.shells_from,
            changed_at: row.changed_at,
        };
        let Some(change) = changed(row) else {
            continue;
        };
        let unnamed = Unnamed { id, change };
        let same = all
            .iter_mut()
            .find(|waiting| waiting.checkout == checkout && waiting.burst.windows == windows);
        match same {
            Some(waiting) => waiting.burst.changes.push(unnamed),
            None => all.push(Waiting {
                checkout,
                burst: Burst {
                    windows,
                    changes: vec![unnamed],
                },
            }),
        }
    }
    all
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
}

impl Asker {
    pub fn new(persist: PersistHandle, decide: Decide) -> Self {
        Self {
            persist,
            decide,
            forgot_at: None,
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
        let every = chrono::Duration::hours(FORGET_EVERY_HOURS);
        if self.forgot_at.is_none_or(|at| now - at >= every) {
            self.persist
                .fleet()
                .forget_author_questions(machine, now)
                .await?;
            self.forgot_at = Some(now);
        }
        let Some(decider) = (self.decide)() else {
            return Ok(Pass::Through);
        };
        let rows = self
            .persist
            .fleet()
            .changes_to_ask_about(machine, now)
            .await?;
        for waiting in bursts(rows) {
            match self.settle_burst(&decider, &waiting, now).await {
                Ok(Pass::Through) => {}
                Ok(Pass::NoModel) => return Ok(Pass::NoModel),
                Err(err) => {
                    tracing::warn!(root = %waiting.checkout, error = %err, "change record: a waiting change could not be settled");
                    let ids: Vec<i64> = waiting.burst.changes.iter().map(|c| c.id).collect();
                    self.persist
                        .fleet()
                        .ask_author_later(&ids, true, now)
                        .await?;
                }
            }
        }
        Ok(Pass::Through)
    }

    async fn settle_burst(
        &self,
        decider: &Decider,
        waiting: &Waiting,
        now: DateTime<Utc>,
    ) -> Result<Pass, PersistError> {
        let git = Git::new(waiting.checkout.clone());
        let windows = waiting.burst.windows;
        let shells = shells_of(&self.persist, &git, &waiting.burst).await?;
        let mut open = Vec::new();
        for unnamed in &waiting.burst.changes {
            let look = look(&self.persist, &git, &unnamed.change, windows, &shells).await?;
            match look.ask {
                Some(facts) => open.push(Open {
                    unnamed: unnamed.clone(),
                    who: look.who,
                    facts,
                }),
                None => self.settle(unnamed, &look.who, now).await?,
            }
        }
        for group in groups(open) {
            for subjects in group.subjects.chunks(FILES_PER_CALL) {
                let asked = self.ask(decider, &git, (&group.candidates, subjects), now);
                if asked.await? == Pass::NoModel {
                    return Ok(Pass::NoModel);
                }
            }
        }
        Ok(Pass::Through)
    }

    async fn ask(
        &self,
        decider: &Decider,
        git: &Git,
        (candidates, subjects): (&[i64], &[Subject]),
        now: DateTime<Utc>,
    ) -> Result<Pass, PersistError> {
        let mut afters = Vec::with_capacity(subjects.len());
        for subject in subjects {
            afters.push(blob_text(git, subject.facts.after_sha.as_deref()).await);
        }
        let files: Vec<Facts<'_>> = subjects
            .iter()
            .zip(&afters)
            .map(|(subject, after)| Facts {
                path: &subject.facts.path,
                calls: &subject.facts.calls,
                runs: &subject.facts.runs,
                after: after.as_deref(),
                changed: subject.facts.changed,
            })
            .collect();
        let answered = author_jev::ask(decider, candidates, &files).await;
        let mut unanswered = Vec::new();
        for (subject, verdict) in subjects.iter().zip(&answered.verdicts) {
            for (unnamed, who) in &subject.changes {
                match verdict {
                    Verdict::Unanswered if decider.applies() => unanswered.push(unnamed.id),
                    Verdict::Named {
                        session,
                        probability,
                    } if decider.applies() => {
                        let judged = Authorship::Judged {
                            session: *session,
                            percent: (probability * 100.0).round() as u32,
                        };
                        self.settle(unnamed, &judged, now).await?;
                    }
                    _ => self.settle(unnamed, who, now).await?,
                }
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
