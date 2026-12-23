use std::time::Duration;

use chrono::Utc;
use futures::StreamExt as _;
use serde::Serialize;

use super::compare::{Comparison, Decision};
use super::groups::{Groups, ReadFind};
use crate::analysis::embeddings::EmbedError;
use crate::lesson_proposer::dedupe::Embedded;
use crate::lesson_proposer::propose::propose;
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
    pub number: i64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindSource {
    pub number: i64,
    pub turn_id: i64,
    pub session_id: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct DryRun {
    pub finds: usize,
    #[serde(flatten)]
    pub written: Groups,
    pub no_rule: Vec<NoRule>,
    pub failed: Vec<NoRule>,
    pub cost_usd: f64,
    #[serde(skip)]
    pub sources: Vec<FindSource>,
}

#[derive(Debug, thiserror::Error)]
pub enum DryRunError {
    #[error(transparent)]
    Database(#[from] PersistError),
    #[error("no model was asked, because the rules could not be compared without embeddings: {0}")]
    Embeddings(#[from] EmbedError),
}

enum Read {
    Rule(i64, Box<SavedProposal>, Embedded),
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
    let reads: Vec<Read> = futures::stream::iter((1..).zip(&candidates))
        .map(|(number, candidate)| read(deps, number, candidate))
        .buffered(READ_AT_ONCE)
        .collect()
        .await;
    let mut run = DryRun {
        finds: candidates.len(),
        sources: (1..).zip(&candidates).map(source).collect(),
        written: Groups::new(deps.persist.sentinel_project_id().await?),
        ..DryRun::default()
    };
    for read in reads {
        match read {
            Read::NoRule(find) => run.no_rule.push(find),
            Read::Failed(find) => run.failed.push(find),
            Read::Rule(number, saved, embedded) => {
                take(deps, &mut run, number, &saved, embedded).await;
            }
        }
    }
    Ok(run)
}

fn source((number, candidate): (i64, &CorrectionCandidate)) -> FindSource {
    FindSource {
        number,
        turn_id: candidate.source.id(),
        session_id: candidate.session_id,
    }
}

async fn read(deps: &ProposerDeps<'_>, number: i64, candidate: &CorrectionCandidate) -> Read {
    let failed = |reason: String| Read::Failed(NoRule { number, reason });
    let saved = match propose_when_free(deps, candidate).await {
        Ok(saved) => saved,
        Err(error) => return failed(error.to_string()),
    };
    let Some(rule) = saved.proposed.generalising_rule() else {
        return Read::NoRule(NoRule {
            number,
            reason: saved.proposed.reason,
        });
    };
    match dedupe::embed_rule(deps.embedding, rule).await {
        Ok(embedded) => Read::Rule(number, Box::new(saved), embedded),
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
    number: i64,
    saved: &SavedProposal,
    embedded: Embedded,
) {
    run.cost_usd += saved.cost_usd.unwrap_or_default();
    let find = read_find(number, saved, &embedded);
    if let Err(reason) = place(deps, run, saved, find, &embedded).await {
        run.failed.push(NoRule { number, reason });
    }
}

fn read_find(number: i64, saved: &SavedProposal, embedded: &Embedded) -> ReadFind {
    let candidate = &saved.candidate;
    ReadFind {
        number,
        session_id: candidate.session_id,
        project_id: candidate.project_id,
        rule: saved.proposed.rule.trim().to_owned(),
        kind: saved.proposed.kind.clone(),
        reason: saved.proposed.reason.clone(),
        missing: candidate.correcting_message.clone().unwrap_or_default(),
        compared: Vec::new(),
        embedding: embedded.vector.clone(),
    }
}

async fn place(
    deps: &ProposerDeps<'_>,
    run: &mut DryRun,
    saved: &SavedProposal,
    mut find: ReadFind,
    embedded: &Embedded,
) -> Result<(), String> {
    let stored = deps
        .persist
        .lessons()
        .lessons_near_find(super::search(saved, embedded))
        .await
        .map_err(|e| e.to_string())?;
    let near = run.written.near(&find, stored);
    let comparison = if near.is_empty() {
        Comparison::alone()
    } else {
        wait_for_a_slot(deps).await;
        super::compare(deps, saved, &find.rule, &near).await?
    };
    run.cost_usd += comparison.cost_usd.unwrap_or_default();
    find.compared = comparison.compared;
    let embedding = lesson_embedding(deps, &comparison.decision).await?;
    run.written
        .take(find, comparison.decision, &near, embedding);
    Ok(())
}

async fn lesson_embedding(
    deps: &ProposerDeps<'_>,
    decision: &Decision,
) -> Result<Vec<f32>, String> {
    match decision {
        Decision::NewLesson { rule, .. } => dedupe::embed_rule(deps.embedding, rule)
            .await
            .map(|embedded| embedded.vector)
            .map_err(|e| e.to_string()),
        Decision::Wait | Decision::Evidence { .. } => Ok(Vec::new()),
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
