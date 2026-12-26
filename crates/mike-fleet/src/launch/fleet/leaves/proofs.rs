use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use super::check_output::result_text;
use super::judge::{CriterionText, JudgeAnswer, JudgeVerdict};
use super::named_check::{Runs, named_commands, runs};
use crate::launch::fleet::check_run::{baseline, is_command};
use crate::launch::fleet::events::{EventKind, FleetEvent};
use crate::launch::fleet::nextest_filter::matched_no_test;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet::{ChangedPathRow, RevisionCheckRow, TreeResultRow};
use crate::store::persistence::fleet_repo::FleetPersist as _;

const LOOK_BACK: Duration = Duration::days(7);
const RECEIPTS_READ: i64 = 200;
const RUNS_READ: i64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    Passed,
    Failed,
    Running,
    Stale,
    NotRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proof {
    pub criterion: String,
    pub command: String,
    pub standing: Standing,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receipt: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip)]
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub receipt: Option<i64>,
    pub command: String,
    pub commit: Option<String>,
    pub isolated: bool,
    pub began_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub exit_code: Option<i32>,
    pub is_trusted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Revision {
    pub commit: String,
    pub landed_at: Option<DateTime<Utc>>,
    pub edited_at: Vec<DateTime<Utc>>,
}

impl Revision {
    fn untouched_between(&self, one: DateTime<Utc>, other: DateTime<Utc>) -> bool {
        let (from, to) = (one.min(other), one.max(other));
        !self.edited_at.iter().any(|at| *at > from && *at <= to)
    }

    pub fn is_what_ran(&self, ran: &Ran) -> bool {
        let same_commit = ran.commit.as_deref() == Some(self.commit.as_str());
        if ran.isolated {
            return same_commit;
        }
        match self.landed_at {
            Some(landed) => self.untouched_between(ran.began_at, landed),
            None => same_commit,
        }
    }
}

impl From<RevisionCheckRow> for Ran {
    fn from(row: RevisionCheckRow) -> Self {
        let ran_nothing = matched_no_test(&row.command, row.exit_code, &row.output_tail);
        Self {
            receipt: Some(row.id),
            isolated: !is_command(&row.run_id) || baseline::is_baseline(&row.run_id),
            command: row.command,
            commit: row.commit_sha,
            began_at: row.began_at,
            finished_at: row.finished_at,
            exit_code: row.exit_code,
            is_trusted: row.verified && !ran_nothing,
        }
    }
}

fn exit_said(text: &str) -> Option<i32> {
    let rest = text.trim_start().strip_prefix("Exit code ")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

pub fn ran_in_bash(row: TreeResultRow) -> Option<Ran> {
    let command = row.command?;
    let text = row.content.as_ref().map(result_text).unwrap_or_default();
    let exit_code = match row.is_error {
        Some(false) => Some(0),
        Some(true) => exit_said(&text),
        None => None,
    };
    let ran_nothing = matched_no_test(&command, exit_code, &text);
    Some(Ran {
        receipt: None,
        command,
        commit: None,
        isolated: false,
        began_at: row.started_at?,
        finished_at: row.finished_at,
        exit_code,
        is_trusted: !ran_nothing,
    })
}

fn settles(ran: &Ran, command: &str) -> bool {
    matches!(runs(&ran.command, command), Runs::Exactly | Runs::Within)
}

fn proof_of(criterion: &str, command: &str, ran: &[Ran], revision: &Revision) -> Proof {
    let mut mine: Vec<&Ran> = ran.iter().filter(|r| settles(r, command)).collect();
    mine.sort_by_key(|r| std::cmp::Reverse((r.began_at, r.receipt)));
    let here = |r: &&&Ran| revision.is_what_ran(r);
    let ended = mine
        .iter()
        .filter(here)
        .find(|r| r.is_trusted && r.finished_at.is_some() && r.exit_code.is_some());
    let running = mine.iter().filter(here).find(|r| r.finished_at.is_none());
    let (standing, of) = match (ended, running) {
        (Some(r), _) if r.exit_code == Some(0) => (Standing::Passed, Some(*r)),
        (Some(r), _) => (Standing::Failed, Some(*r)),
        (None, Some(r)) => (Standing::Running, Some(*r)),
        (None, None) if mine.iter().any(|r| !revision.is_what_ran(r)) => {
            (Standing::Stale, mine.first().copied())
        }
        (None, None) => (Standing::NotRun, None),
    };
    Proof {
        criterion: criterion.to_owned(),
        command: command.to_owned(),
        standing,
        receipt: of.and_then(|r| r.receipt),
        exit_code: of.and_then(|r| r.exit_code),
        finished_at: of.and_then(|r| r.finished_at),
    }
}

pub fn proofs(criteria: &[CriterionText], ran: &[Ran], revision: &Revision) -> Vec<Proof> {
    criteria
        .iter()
        .flat_map(|criterion| {
            named_commands(&criterion.check)
                .into_iter()
                .map(|command| proof_of(&criterion.id, &command, ran, revision))
        })
        .collect()
}

pub fn failed(proofs: &[Proof]) -> Vec<&Proof> {
    proofs
        .iter()
        .filter(|p| p.standing == Standing::Failed)
        .collect()
}

pub fn complete(proofs: &[Proof]) -> bool {
    proofs.iter().all(|p| p.standing == Standing::Passed)
}

pub fn needed(failed: &[&Proof], commit: &str) -> String {
    let short = commit.get(..10).unwrap_or(commit);
    failed
        .iter()
        .map(|p| {
            let receipt = p
                .receipt
                .map_or_else(String::new, |id| format!(", receipt {id}"));
            format!(
                "The check of criterion {} ended with exit {} at {short}{receipt}: `{}`. Make it pass on the commit you report.",
                p.criterion,
                p.exit_code.unwrap_or(1),
                p.command
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn held_to(answer: JudgeAnswer, proofs: &[Proof]) -> JudgeAnswer {
    let failed: Vec<&Proof> = failed(proofs)
        .into_iter()
        .filter(|p| answer.criteria.contains(&p.criterion))
        .collect();
    if answer.verdict != JudgeVerdict::Pass || failed.is_empty() {
        return answer;
    }
    let unmet: BTreeSet<String> = failed.iter().map(|p| p.criterion.clone()).collect();
    JudgeAnswer {
        verdict: JudgeVerdict::Fail,
        criteria: unmet.into_iter().collect(),
        needed: Some(needed(&failed, &answer.sha)),
        observation: format!(
            "{} A check that a criterion names failed on this commit, so the criterion is not met.",
            answer.observation.trim()
        ),
        ..answer
    }
}

pub fn landed_at(events: &[FleetEvent], commit: &str) -> Option<DateTime<Utc>> {
    events
        .iter()
        .filter(|e| e.kind == EventKind::CommitLanded)
        .filter(|e| e.payload.get("sha").and_then(serde_json::Value::as_str) == Some(commit))
        .map(|e| e.occurred_at)
        .min()
}

pub fn paths_in(patches: &[String]) -> Vec<String> {
    let paths: BTreeSet<String> = patches
        .iter()
        .flat_map(|patch| patch.lines())
        .filter_map(|line| line.strip_prefix("diff --git a/"))
        .filter_map(|line| line.split_once(" b/"))
        .map(|(_, path)| path.to_owned())
        .collect();
    paths.into_iter().collect()
}

async fn bash_runs(persist: &PersistHandle, run: &str, commands: &BTreeSet<String>) -> Vec<Ran> {
    let since = Utc::now() - LOOK_BACK;
    let mut out = Vec::new();
    for command in commands {
        match persist
            .fleet()
            .tree_results(run, Some(command), since, RUNS_READ)
            .await
        {
            Ok(rows) => out.extend(rows.into_iter().filter_map(ran_in_bash)),
            Err(error) => {
                tracing::warn!(%run, %error, "leaf judge: a named check's runs could not be read");
            }
        }
    }
    out
}

pub async fn collect(
    persist: &PersistHandle,
    run: &str,
    criteria: &[CriterionText],
    (commit, landed, patches): (&str, Option<DateTime<Utc>>, &[String]),
) -> Vec<Proof> {
    let commands: BTreeSet<String> = criteria
        .iter()
        .flat_map(|c| named_commands(&c.check))
        .collect();
    if commands.is_empty() {
        return Vec::new();
    }
    let edits: Vec<ChangedPathRow> = persist
        .fleet()
        .edits_of_paths(run, &paths_in(patches))
        .await
        .unwrap_or_default();
    let revision = Revision {
        commit: commit.to_owned(),
        landed_at: landed,
        edited_at: edits.into_iter().map(|e| e.seen_at).collect(),
    };
    let receipts = persist
        .fleet()
        .revision_checks(run, Utc::now() - LOOK_BACK, RECEIPTS_READ)
        .await
        .unwrap_or_else(|error| {
            tracing::warn!(%run, %error, "leaf judge: the run's receipts could not be read");
            Vec::new()
        });
    let mut ran: Vec<Ran> = receipts.into_iter().map(Ran::from).collect();
    ran.extend(bash_runs(persist, run, &commands).await);
    proofs(criteria, &ran, &revision)
}

#[cfg(test)]
#[path = "proofs_tests.rs"]
mod tests;
