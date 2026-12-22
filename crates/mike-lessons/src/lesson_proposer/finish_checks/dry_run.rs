use std::fmt::Write as _;
use std::time::Duration;

use chrono::Utc;
use futures::StreamExt as _;
use serde::Serialize;

use super::groups::{Groups, Outcome, ReadFind};
use super::{Decided, decide};
use crate::analysis::embeddings::EmbedError;
use crate::lesson_proposer::dedupe::Embedded;
use crate::lesson_proposer::propose::propose;
use crate::lesson_proposer::relate::WriteTimeVerdict;
use crate::lesson_proposer::replay::{self, Spend};
use crate::lesson_proposer::select::CANDIDATE_LOOKBACK_DAYS;
use crate::lesson_proposer::{ProposerDeps, dedupe};
use crate::llm::LlmError;
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons::proposals::CorrectionCandidate;
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const READ_AT_ONCE: usize = 4;
const SLOT_WAIT: Duration = Duration::from_secs(1);
const SLOT_WAITS: usize = 300;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NoRule {
    pub turn_id: i64,
    pub reason: String,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct DryRun {
    pub finds: usize,
    #[serde(flatten)]
    pub written: Groups,
    pub no_rule: Vec<NoRule>,
    pub failed: Vec<NoRule>,
    pub proposer_cost_usd: f64,
}

#[derive(Debug, thiserror::Error)]
pub enum DryRunError {
    #[error(transparent)]
    Database(#[from] PersistError),
    #[error("no model was asked, because the rules could not be compared without embeddings: {0}")]
    Embeddings(#[from] EmbedError),
}

enum Read {
    Rule(Box<SavedProposal>, Embedded),
    NoRule(NoRule),
    Failed(NoRule),
}

pub async fn run(deps: &ProposerDeps<'_>, limit: i64) -> Result<DryRun, DryRunError> {
    dedupe::embed_rule(deps.embedding, "Can rules be compared?").await?;
    let since = Utc::now() - chrono::Duration::days(CANDIDATE_LOOKBACK_DAYS);
    let turn_ids = deps
        .persist
        .lessons()
        .finish_check_finds(since, limit)
        .await?;
    let candidates = deps
        .persist
        .lessons()
        .finish_check_candidates(&turn_ids)
        .await?;
    let reads: Vec<Read> = futures::stream::iter(&candidates)
        .map(|candidate| read(deps, candidate))
        .buffered(READ_AT_ONCE)
        .collect()
        .await;
    let mut run = DryRun {
        finds: candidates.len(),
        ..DryRun::default()
    };
    for read in reads {
        match read {
            Read::NoRule(find) => run.no_rule.push(find),
            Read::Failed(find) => run.failed.push(find),
            Read::Rule(saved, embedded) => take(deps, &mut run, &saved, embedded).await,
        }
    }
    Ok(run)
}

async fn read(deps: &ProposerDeps<'_>, candidate: &CorrectionCandidate) -> Read {
    let turn_id = candidate.source.id();
    let failed = |reason: String| Read::Failed(NoRule { turn_id, reason });
    let saved = match propose_when_free(deps, candidate).await {
        Ok(saved) => saved,
        Err(error) => return failed(error.to_string()),
    };
    let Some(rule) = saved.proposed.generalising_rule() else {
        return Read::NoRule(NoRule {
            turn_id,
            reason: saved.proposed.reason,
        });
    };
    match dedupe::embed_rule(deps.embedding, rule).await {
        Ok(embedded) => Read::Rule(Box::new(saved), embedded),
        Err(error) => failed(error.to_string()),
    }
}

async fn propose_when_free(
    deps: &ProposerDeps<'_>,
    candidate: &CorrectionCandidate,
) -> Result<SavedProposal, LlmError> {
    let mut waits = 0;
    loop {
        match propose(deps, candidate).await {
            Err(LlmError::RateLimited { .. }) if waits < SLOT_WAITS => {
                waits += 1;
                tokio::time::sleep(SLOT_WAIT).await;
            }
            answered => return answered.map(|(saved, _)| saved),
        }
    }
}

async fn take(
    deps: &ProposerDeps<'_>,
    run: &mut DryRun,
    saved: &SavedProposal,
    embedded: Embedded,
) {
    run.proposer_cost_usd += saved.cost_usd.unwrap_or_default();
    let find = read_find(saved, &embedded);
    if let Err(reason) = place(deps, &mut run.written, saved, find, &embedded).await {
        run.failed.push(NoRule {
            turn_id: saved.candidate.source.id(),
            reason,
        });
    }
}

fn read_find(saved: &SavedProposal, embedded: &Embedded) -> ReadFind {
    let candidate = &saved.candidate;
    ReadFind {
        turn_id: candidate.source.id(),
        session_id: candidate.session_id,
        project_id: candidate.project_id,
        rule: saved.proposed.rule.trim().to_owned(),
        kind: saved.proposed.kind.clone(),
        reason: saved.proposed.reason.clone(),
        missing: candidate.correcting_message.clone().unwrap_or_default(),
        embedding: embedded.vector.clone(),
    }
}

async fn place(
    deps: &ProposerDeps<'_>,
    written: &mut Groups,
    saved: &SavedProposal,
    find: ReadFind,
    embedded: &Embedded,
) -> Result<(), String> {
    let stored = replay::nearest_lessons(deps, saved, embedded).await?;
    let near = written.nearest(&find, stored);
    let left_out_before = written.left_out_before(&find);
    if near.is_empty() && !left_out_before {
        written.wait(find);
        return Ok(());
    }
    wait_for_a_slot(deps).await;
    let verdict = replay::related_verdict(deps, saved, &find.rule, &near, Spend::Uncounted).await?;
    match decide(verdict, left_out_before) {
        Decided::Wait => written.wait(find),
        Decided::Write(verdict) => {
            let embedding = stored_embedding(deps, &verdict, embedded).await?;
            written.write(find, &verdict, &near, embedding);
        }
    }
    Ok(())
}

async fn stored_embedding(
    deps: &ProposerDeps<'_>,
    verdict: &WriteTimeVerdict,
    embedded: &Embedded,
) -> Result<Vec<f32>, String> {
    match verdict.replacement() {
        Some(text) => dedupe::embed_rule(deps.embedding, text)
            .await
            .map(|embedded| embedded.vector)
            .map_err(|e| e.to_string()),
        None => Ok(embedded.vector.clone()),
    }
}

async fn wait_for_a_slot(deps: &ProposerDeps<'_>) {
    for _ in 0..SLOT_WAITS {
        if deps.llm.budget().calls_now > 0 {
            return;
        }
        tokio::time::sleep(SLOT_WAIT).await;
    }
}

impl DryRun {
    pub fn render(&self, whole_finds: bool) -> String {
        let mut out = String::new();
        for (index, group) in self.written.groups.iter().enumerate() {
            let _ = write!(out, "Group {} (project {}): ", index + 1, group.project_id);
            write_outcome(&mut out, &group.outcome);
            for find in &group.finds {
                write_find(&mut out, find, whole_finds);
            }
            out.push('\n');
        }
        write_waiting(&mut out, &self.written.waiting);
        write_reasons(&mut out, "Without a rule", &self.no_rule);
        write_reasons(&mut out, "Not read", &self.failed);
        out.push_str(&self.totals());
        out
    }

    fn totals(&self) -> String {
        let count = |wanted: fn(&Outcome) -> bool| {
            self.written
                .groups
                .iter()
                .filter(|group| wanted(&group.outcome))
                .count()
        };
        format!(
            "Finds: {}. New lessons: {}. Lessons given evidence: {}. Already covered: {}. Waiting for a repeat: {}. Without a rule: {}. Not read: {}.\nReading the finds cost {:.4} USD; comparing their rules is not in that figure. Nothing was written.\n",
            self.finds,
            count(|outcome| matches!(outcome, Outcome::NewLesson { .. })),
            count(|outcome| matches!(outcome, Outcome::EvidenceFor(_))),
            count(|outcome| matches!(outcome, Outcome::CoveredBy { .. })),
            self.written.waiting.len(),
            self.no_rule.len(),
            self.failed.len(),
            self.proposer_cost_usd,
        )
    }
}

fn write_outcome(out: &mut String, outcome: &Outcome) {
    match outcome {
        Outcome::NewLesson { text, replaces } => {
            let _ = writeln!(out, "NEW LESSON\n  {text}");
            for lesson in replaces {
                let _ = writeln!(
                    out,
                    "  replaces lesson {}: {}",
                    lesson.lesson_id, lesson.text
                );
            }
        }
        Outcome::EvidenceFor(lesson) => {
            let _ = writeln!(
                out,
                "EVIDENCE FOR LESSON {}\n  {}",
                lesson.lesson_id, lesson.text
            );
        }
        Outcome::CoveredBy { file } => {
            let _ = writeln!(out, "NOTHING WRITTEN, ALREADY IN {file}");
        }
    }
}

fn write_find(out: &mut String, find: &ReadFind, whole: bool) {
    let _ = writeln!(
        out,
        "  - turn {} in session {}: {}\n    {}",
        find.turn_id, find.session_id, find.rule, find.reason
    );
    if whole {
        for line in find.missing.lines() {
            let _ = writeln!(out, "    | {line}");
        }
    }
}

fn write_waiting(out: &mut String, waiting: &[ReadFind]) {
    if waiting.is_empty() {
        return;
    }
    let _ = writeln!(out, "Left out by one session only, so no lesson:");
    for find in waiting {
        write_find(out, find, false);
    }
    out.push('\n');
}

fn write_reasons(out: &mut String, heading: &str, finds: &[NoRule]) {
    if finds.is_empty() {
        return;
    }
    let _ = writeln!(out, "{heading} ({}):", finds.len());
    for find in finds {
        let _ = writeln!(out, "  - turn {}: {}", find.turn_id, find.reason);
    }
    out.push('\n');
}

#[cfg(test)]
#[path = "dry_run_tests.rs"]
mod tests;
