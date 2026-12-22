pub mod dry_run;
pub mod groups;
pub mod part;

use chrono::{Duration, Utc};

use super::dedupe::Embedded;
use super::relate::{NEIGHBOUR_MAX_DISTANCE, WriteAction, WriteTimeVerdict};
use super::replay::{self, Spend};
use super::select::{self, CANDIDATE_LOOKBACK_DAYS};
use super::{ProposerDeps, ProposerReport, WriteOutcome};
use crate::store::persistence::lessons::proposals::finish_checks::{FindSearch, WaitingFind};
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

#[derive(Debug, Clone, PartialEq)]
pub enum Decided {
    Wait,
    Write(WriteTimeVerdict),
}

pub fn decide(verdict: WriteTimeVerdict, left_out_before: bool) -> Decided {
    if left_out_before {
        return Decided::Write(verdict);
    }
    match &verdict.action {
        WriteAction::Skip { .. } | WriteAction::Discard { .. } => Decided::Write(verdict),
        WriteAction::Replace { .. } => as_evidence(verdict).map_or(Decided::Wait, Decided::Write),
        WriteAction::Store => Decided::Wait,
    }
}

fn as_evidence(verdict: WriteTimeVerdict) -> Option<WriteTimeVerdict> {
    let mut matched = verdict
        .relations
        .iter()
        .find(|relation| matches!(relation.kind.as_str(), "supersedes" | "refines"))?
        .clone();
    "recurs".clone_into(&mut matched.kind);
    Some(WriteTimeVerdict {
        action: WriteAction::Skip {
            target: matched.to_lesson_id,
        },
        relations: vec![matched],
        ..verdict
    })
}

pub async fn examine(deps: &ProposerDeps<'_>, report: &mut ProposerReport) {
    let selected = select::select_finish_checks(deps.persist, deps.settings).await;
    let candidates = super::rows_or_log(selected);
    report.candidates += candidates.len();
    for candidate in &candidates {
        if !super::provider_is_open(deps, candidate, report).await
            || !reserve(deps, report).await
            || !super::examine_candidate(deps, report, candidate).await
        {
            break;
        }
    }
}

async fn reserve(deps: &ProposerDeps<'_>, report: &mut ProposerReport) -> bool {
    let ceiling = deps.settings.finish_checks.max_per_day;
    match deps.persist.lessons().reserve_find_call(ceiling).await {
        Ok(reserved) => {
            report.budget_exhausted |= !reserved;
            reserved
        }
        Err(error) => {
            tracing::warn!(%error, "lesson_proposer: reserving a call for a find failed");
            report.errors += 1;
            false
        }
    }
}

pub async fn apply(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    rule: &str,
    embedded: &Embedded,
) -> Result<WriteOutcome, String> {
    let before = waiting_finds(deps, saved, embedded).await?;
    let left_out_before = before.iter().any(|find| find.other_session);
    let near = replay::nearest_lessons(deps, saved, embedded).await?;
    let decided = if near.is_empty() && !left_out_before {
        Decided::Wait
    } else {
        let verdict = replay::related_verdict(deps, saved, rule, &near, Spend::Finds).await?;
        decide(verdict, left_out_before)
    };
    match decided {
        Decided::Wait => wait(deps, saved, embedded).await,
        Decided::Write(verdict) => {
            let outcome =
                replay::write_down(deps, saved, false, Some(embedded), Some(&verdict)).await?;
            give_waiting_finds(deps, outcome, &before).await?;
            Ok(outcome)
        }
    }
}

async fn waiting_finds(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    embedded: &Embedded,
) -> Result<Vec<WaitingFind>, String> {
    deps.persist
        .lessons()
        .waiting_finds_like(FindSearch {
            project_id: saved.candidate.project_id,
            session_id: saved.candidate.session_id,
            embedding: &embedded.vector,
            embedding_model: &embedded.model,
            since: Utc::now() - Duration::days(CANDIDATE_LOOKBACK_DAYS),
            max_distance: NEIGHBOUR_MAX_DISTANCE,
        })
        .await
        .map_err(|e| e.to_string())
}

async fn wait(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    embedded: &Embedded,
) -> Result<WriteOutcome, String> {
    deps.persist
        .lessons()
        .await_repeat(
            saved.candidate.source.id(),
            &embedded.vector,
            &embedded.model,
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(WriteOutcome::AwaitingRepeat)
}

async fn give_waiting_finds(
    deps: &ProposerDeps<'_>,
    outcome: WriteOutcome,
    before: &[WaitingFind],
) -> Result<(), String> {
    let Some(lesson_id) = outcome.lesson_id() else {
        return Ok(());
    };
    let turn_ids: Vec<i64> = before.iter().map(|find| find.turn_id).collect();
    deps.persist
        .lessons()
        .give_finds_to_lesson(lesson_id, &turn_ids)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
