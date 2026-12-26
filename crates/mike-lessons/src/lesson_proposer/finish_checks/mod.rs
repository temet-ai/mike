pub mod compare;
pub mod dry_run;
pub mod groups;
pub mod part;
pub mod reach;
mod render;

use chrono::{Duration, Utc};

use self::compare::{Comparison, Decision, Near, NewFind};
use self::reach::Reach;
use super::dedupe::{self, Embedded};
use super::select::{self, CANDIDATE_LOOKBACK_DAYS};
use super::write::{self, shape_at_write};
use super::{ProposerDeps, ProposerReport, WriteOutcome};
use crate::store::persistence::lessons::proposals::finish_checks::{FindSearch, FromFinds};
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons::proposals::{EvidenceWrite, NewCandidateLesson};
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const DAY_IS_SPENT: &str =
    "the day's calls for finds are spent; this find is compared at a later tick";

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
    match reserve_call(deps).await {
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

async fn reserve_call(deps: &ProposerDeps<'_>) -> Result<bool, String> {
    deps.persist
        .lessons()
        .reserve_find_call(deps.settings.finish_checks.max_per_day)
        .await
        .map_err(|e| e.to_string())
}

fn search<'a>(saved: &SavedProposal, embedded: &'a Embedded) -> FindSearch<'a> {
    FindSearch {
        project_id: saved.candidate.project_id,
        session_id: saved.candidate.session_id,
        embedding: &embedded.vector,
        embedding_model: &embedded.model,
        since: Utc::now() - Duration::days(CANDIDATE_LOOKBACK_DAYS),
    }
}

async fn nearest(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    embedded: &Embedded,
) -> Result<Near, String> {
    let search = search(saved, embedded);
    let lessons = deps.persist.lessons();
    Ok(Near {
        finds: lessons
            .waiting_finds_near(search)
            .await
            .map_err(|e| e.to_string())?,
        lessons: lessons
            .lessons_near_find(search)
            .await
            .map_err(|e| e.to_string())?,
    })
}

async fn compare(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    rule: &str,
    near: &Near,
) -> Result<Comparison, String> {
    let new = NewFind {
        rule,
        left_out: &saved.proposed.reason,
    };
    let prompt = &deps.settings.finish_checks.compare_prompt;
    compare::call(deps.llm, prompt, new, near, deps.settings.max_chars)
        .await
        .map_err(|e| e.to_string())
}

pub async fn apply(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    rule: &str,
    embedded: &Embedded,
) -> Result<WriteOutcome, String> {
    let near = nearest(deps, saved, embedded).await?;
    if near.is_empty() {
        return wait(deps, saved, embedded).await;
    }
    if !reserve_call(deps).await? {
        return Err(DAY_IS_SPENT.to_owned());
    }
    match compare(deps, saved, rule, &near).await?.decision {
        Decision::Wait => wait(deps, saved, embedded).await,
        Decision::Evidence { lesson_id, finds } => {
            back_lesson(deps, saved, &near, lesson_id, &finds).await
        }
        Decision::NewLesson { rule, finds } => new_lesson(deps, saved, &near, &rule, &finds).await,
    }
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

fn evidence(saved: &SavedProposal, lesson_id: Option<i64>) -> EvidenceWrite<'_> {
    EvidenceWrite {
        source: saved.candidate.source.clone(),
        operator_turn_id: saved.candidate.operator_turn_id,
        lesson_id,
        similar: &saved.similar,
        model: &saved.model,
        cost_usd: saved.cost_usd,
        generation_id: saved.generation_id.as_deref(),
        reason: &saved.proposed.reason,
    }
}

async fn no_project(deps: &ProposerDeps<'_>) -> Result<i64, String> {
    deps.persist
        .sentinel_project_id()
        .await
        .map_err(|e| e.to_string())
}

async fn promote(deps: &ProposerDeps<'_>, lesson_id: i64) -> Result<bool, String> {
    write::maybe_promote(deps.persist, deps.settings, lesson_id)
        .await
        .map_err(|e| e.to_string())
}

async fn back_lesson(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    near: &Near,
    lesson_id: i64,
    finds: &[i64],
) -> Result<WriteOutcome, String> {
    let projects = near.projects_behind(saved.candidate.project_id, finds);
    let no_project = no_project(deps).await?;
    let shared = near
        .lesson(lesson_id)
        .is_some_and(|lesson| lesson.is_shared_with(&projects, no_project));
    deps.persist
        .lessons()
        .back_lesson_with_finds(evidence(saved, Some(lesson_id)), finds, shared)
        .await
        .map_err(|e| e.to_string())?;
    let promoted = promote(deps, lesson_id).await?;
    Ok(WriteOutcome::Reinforced {
        lesson_id,
        promoted,
    })
}

async fn new_lesson(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    near: &Near,
    rule: &str,
    finds: &[i64],
) -> Result<WriteOutcome, String> {
    let projects = near.projects_behind(saved.candidate.project_id, finds);
    let reach = Reach::of(&projects, no_project(deps).await?);
    let embedded = dedupe::embed_rule(deps.embedding, rule)
        .await
        .map_err(|e| e.to_string())?;
    let shape = shape_at_write(deps.decisions, rule, deps.settings.max_chars);
    let created = deps
        .persist
        .lessons()
        .create_candidate_lesson(
            NewCandidateLesson {
                kind: &saved.proposed.kind,
                text: rule,
                source_turn_id: saved.candidate.operator_turn_id,
                session_db_id: saved.candidate.session_id,
                request_id: None,
                embedding: &embedded.vector,
                embedding_model: &embedded.model,
                shape: shape.as_ref(),
                relations: &[],
                placement: None,
                from_finds: Some(FromFinds {
                    reach,
                    others: finds,
                }),
            },
            evidence(saved, None),
        )
        .await
        .map_err(|e| e.to_string())?;
    let Some(lesson_id) = created else {
        return Ok(WriteOutcome::SessionHasNoProject);
    };
    let promoted = promote(deps, lesson_id).await?;
    Ok(WriteOutcome::Created {
        lesson_id,
        promoted,
    })
}
