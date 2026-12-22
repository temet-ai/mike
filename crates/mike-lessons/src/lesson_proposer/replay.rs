use super::dedupe::Embedded;
use super::relate::{self, NewLessonContext, RelateAnswer, WriteTimeVerdict};
use super::relate_pick::{self, Jev};
use super::{
    ProposerDeps, ProposerReport, WriteOutcome, embedding_for_rule, finish_checks, guidance, write,
};
use crate::bounded_map::BoundedMap;
use crate::llm::decisions::record::DecisionSubject;
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons::proposals::ProposalSource;
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons::write_time::{NeighbourLesson, NeighbourSearch};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_knowledge::GuidanceRow;

pub async fn retry_pending(deps: &ProposerDeps<'_>, report: &mut ProposerReport) {
    let pending = match deps.persist.lessons().pending_lesson_proposals(40).await {
        Ok(pending) => pending,
        Err(error) => {
            tracing::warn!(%error, "lesson_proposer: failed to load pending proposals");
            report.errors += 1;
            return;
        }
    };
    for saved in pending {
        retry_one(deps, report, &saved).await;
    }
}

async fn retry_one(deps: &ProposerDeps<'_>, report: &mut ProposerReport, saved: &SavedProposal) {
    match apply_saved(deps, saved).await {
        Ok(outcome) => report.record(outcome),
        Err(error) => {
            tracing::warn!(%error, source = ?saved.candidate.source,
                "lesson_proposer: replay failed; saved output retained");
            report.errors += 1;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spend {
    Corrections,
    Finds,
    Uncounted,
}

async fn reserved(deps: &ProposerDeps<'_>, spend: Spend) -> Result<bool, PersistError> {
    let lessons = deps.persist.lessons();
    match spend {
        Spend::Uncounted => Ok(true),
        Spend::Finds => {
            lessons
                .reserve_find_call(deps.settings.finish_checks.max_per_day)
                .await
        }
        Spend::Corrections => {
            let daily_limit = deps
                .settings
                .quiet
                .effective_limit(deps.persist, deps.settings.max_per_day)
                .await;
            lessons.reserve_lesson_proposer_call(daily_limit).await
        }
    }
}

async fn take_from_the_day(deps: &ProposerDeps<'_>, spend: Spend) -> Result<(), String> {
    if !reserved(deps, spend).await.map_err(|e| e.to_string())? {
        return Err("the lesson proposer's daily call budget is spent; the write-time decision waits for the next tick".to_owned());
    }
    Ok(())
}

async fn model_answer(
    deps: &ProposerDeps<'_>,
    rule: &str,
    neighbours: &[NeighbourLesson],
    shown: &[GuidanceRow],
    spend: Spend,
) -> Result<RelateAnswer, String> {
    take_from_the_day(deps, spend).await?;
    let system = &deps.settings.prompts.relate;
    let max_chars = deps.settings.max_chars;
    let (answer, _usage) = relate::call(deps.llm, system, rule, neighbours, shown, max_chars)
        .await
        .map_err(|e| e.to_string())?;
    Ok(answer)
}

async fn decided_answer(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    rule: &str,
    neighbours: &[NeighbourLesson],
    shown: &[GuidanceRow],
    spend: Spend,
) -> Result<RelateAnswer, String> {
    let subject = DecisionSubject {
        session_id: Some(saved.candidate.session_id),
        operator_turn_id: Some(saved.candidate.operator_turn_id),
        project_id: Some(saved.candidate.project_id),
        ..DecisionSubject::default()
    };
    let jev = Jev::new(deps.decisions);
    let decided = match jev.as_ref() {
        Some(jev) => relate_pick::relate_answer(jev, rule, neighbours, shown, subject).await,
        None => None,
    };
    let Some(mut answer) = decided else {
        return model_answer(deps, rule, neighbours, shown, spend).await;
    };
    if relate_pick::needs_replacement(&answer) {
        answer.replacement = model_answer(deps, rule, neighbours, shown, spend)
            .await
            .map(|m| m.replacement)
            .unwrap_or_default();
    }
    Ok(answer)
}

pub async fn nearest_lessons(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    embedded: &Embedded,
) -> Result<Vec<NeighbourLesson>, String> {
    deps.persist
        .lessons()
        .find_lesson_neighbours(NeighbourSearch {
            project_id: saved.candidate.project_id,
            embedding: &embedded.vector,
            embedding_model: &embedded.model,
            stage_role: saved.candidate.source.stage_role(),
            max_distance: relate::NEIGHBOUR_MAX_DISTANCE,
            limit: relate::NEIGHBOUR_LIMIT,
        })
        .await
        .map_err(|e| e.to_string())
}

pub async fn related_verdict(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    rule: &str,
    neighbours: &[NeighbourLesson],
    spend: Spend,
) -> Result<WriteTimeVerdict, String> {
    let shown = guidance::closest_to_text(deps, saved.candidate.project_id, rule).await;
    let answer = decided_answer(deps, saved, rule, neighbours, &shown, spend).await?;
    let context = NewLessonContext {
        source: saved.candidate.source.clone(),
        source_turn_id: saved.candidate.operator_turn_id,
        max_chars: deps.settings.max_chars,
    };
    let verdict = relate::resolve(&answer, neighbours, &shown, &context);
    for note in &verdict.notes {
        tracing::warn!(
            source = ?saved.candidate.source,
            note,
            "lesson_proposer: write-time decision adjusted"
        );
    }
    Ok(verdict)
}

fn wants_relation(deps: &ProposerDeps<'_>, saved: &SavedProposal, prod: bool) -> Option<String> {
    if !saved.candidate.is_confident(deps.settings.min_confidence) {
        return None;
    }
    write::accepted_rule(&saved.proposed, prod).map(str::to_owned)
}

const PROD_ANSWERS_KEPT: usize = 10_000;

static PROD_ANSWERS: std::sync::LazyLock<BoundedMap<ProposalSource, bool>> =
    std::sync::LazyLock::new(|| BoundedMap::new(PROD_ANSWERS_KEPT));

async fn is_prod_message(deps: &ProposerDeps<'_>, saved: &SavedProposal) -> bool {
    let candidate = &saved.candidate;
    if candidate.source.verdict_id().is_none() {
        return false;
    }
    let Some(message) = candidate.correcting_message.as_deref() else {
        return false;
    };
    if let Some(known) = PROD_ANSWERS.get(&candidate.source) {
        return known;
    }
    let decider = deps
        .decisions
        .and_then(|env| env.decider(crate::steerer::prod_point::POINT));
    let answer = crate::steerer::prod_point::detect(
        decider.as_ref(),
        message,
        candidate.final_assistant_text.as_deref(),
        DecisionSubject {
            session_id: Some(candidate.session_id),
            operator_turn_id: Some(candidate.operator_turn_id),
            ..DecisionSubject::default()
        },
    )
    .await;
    PROD_ANSWERS.insert(candidate.source.clone(), answer);
    answer
}

pub async fn apply_saved(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
) -> Result<WriteOutcome, String> {
    deps.persist
        .lessons()
        .touch_lesson_proposal(&saved.candidate.source)
        .await
        .map_err(|e| e.to_string())?;
    let prod = is_prod_message(deps, saved).await;
    let rule = wants_relation(deps, saved, prod);
    let embedded = embedding_for_rule(deps.embedding, rule.as_deref()).await;
    let verdict = match (rule.as_deref(), &embedded) {
        (Some(rule), Some(embedded)) => {
            if saved.candidate.source.finish_check_turn_id().is_some() {
                return finish_checks::apply(deps, saved, rule, embedded).await;
            }
            let near = nearest_lessons(deps, saved, embedded).await?;
            Some(related_verdict(deps, saved, rule, &near, Spend::Corrections).await?)
        }
        _ => None,
    };
    write_down(deps, saved, prod, embedded.as_ref(), verdict.as_ref()).await
}

pub async fn write_down(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    prod: bool,
    embedded: Option<&Embedded>,
    verdict: Option<&WriteTimeVerdict>,
) -> Result<WriteOutcome, String> {
    let replacement = verdict.and_then(WriteTimeVerdict::replacement);
    let replacement_embedded = embedding_for_rule(deps.embedding, replacement).await;
    let decision = write::Decision {
        prod,
        candidate: &saved.candidate,
        proposed: &saved.proposed,
        embedding: if replacement.is_some() {
            replacement_embedded.as_ref()
        } else {
            embedded
        },
        verdict,
        model: &saved.model,
        cost_usd: saved.cost_usd,
        generation_id: saved.generation_id.as_deref(),
        similar: &saved.similar,
    };
    write::decide_and_write(deps.persist, deps.settings, &decision)
        .await
        .map_err(|e| e.to_string())
}
