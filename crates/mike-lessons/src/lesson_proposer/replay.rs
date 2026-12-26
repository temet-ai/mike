use std::time::Duration;

use super::dedupe::Embedded;
use super::relate::{self, NewLessonContext, RelateAnswer, WriteTimeVerdict};
use super::relate_pick::{self, Jev, Proposal, Related};
use super::{
    ProposerDeps, ProposerReport, WriteOutcome, embedding_for_rule, finish_checks, guidance, write,
};
use crate::lesson_evidence::keys;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::record::DecisionSubject;
use crate::llm::decisions::remembered::Remembered;
use crate::llm::decisions::trace;
use crate::steerer::prod_point::{self, Nudge};
use crate::store::persistence::lessons::proposals::ProposalSource;
use crate::store::persistence::lessons::proposals::queue::SavedProposal;
use crate::store::persistence::lessons::unusable_answers::UnusableAnswers;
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

async fn model_answer(
    deps: &ProposerDeps<'_>,
    rule: &str,
    neighbours: &[NeighbourLesson],
    shown: &[GuidanceRow],
) -> Result<RelateAnswer, String> {
    let daily_limit = deps
        .settings
        .quiet
        .effective_limit(deps.persist, deps.settings.max_per_day)
        .await;
    let reserved = deps
        .persist
        .lessons()
        .reserve_lesson_proposer_call(daily_limit)
        .await
        .map_err(|e| e.to_string())?;
    if !reserved {
        return Err("the lesson proposer's daily call budget is spent; the write-time decision waits for the next tick".to_owned());
    }
    let system = &deps.settings.prompts.relate;
    let max_chars = deps.settings.max_chars;
    let (answer, _usage) = relate::call(deps.llm, system, rule, neighbours, shown, max_chars)
        .await
        .map_err(|e| e.to_string())?;
    Ok(answer)
}

async fn decided_answer(
    deps: &ProposerDeps<'_>,
    jev: Option<&Jev>,
    proposal: Proposal<'_>,
    neighbours: &[NeighbourLesson],
    shown: &[GuidanceRow],
) -> Result<(RelateAnswer, Option<Asked>), String> {
    let rule = proposal.rule;
    if let Some((mut answer, twin)) = relate_pick::repeated_lesson(rule, neighbours) {
        let asked = jev.and_then(|jev| relate_pick::repeat_settled(jev, proposal, twin));
        answer.attempt_id = asked.as_ref().and_then(|asked| asked.attempt_id);
        return Ok((answer, asked));
    }
    let decided = match jev {
        Some(jev) => relate_pick::relate_answer(jev, proposal, neighbours, shown).await,
        None => None,
    };
    let Some(Related { mut answer, asked }) = decided else {
        let answer = model_answer(deps, rule, neighbours, shown).await?;
        return Ok((answer, None));
    };
    if relate_pick::needs_replacement(&answer) {
        answer.replacement = model_answer(deps, rule, neighbours, shown)
            .await
            .map(|m| m.replacement)
            .unwrap_or_default();
    }
    Ok((answer, Some(asked)))
}

fn proposal_of<'a>(saved: &SavedProposal, rule: &'a str) -> Proposal<'a> {
    Proposal {
        key: keys::proposal(&saved.candidate.source),
        rule,
        subject: DecisionSubject {
            session_id: Some(saved.candidate.session_id),
            operator_turn_id: Some(saved.candidate.operator_turn_id),
            project_id: Some(saved.candidate.project_id),
            ..DecisionSubject::default()
        },
    }
}

async fn related_verdict(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
    rule: &str,
    embedded: &Embedded,
) -> Result<WriteTimeVerdict, String> {
    let neighbours = deps
        .persist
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
        .map_err(|e| e.to_string())?;
    let shown = guidance::closest_to_text(deps, saved.candidate.project_id, rule).await;
    let jev = Jev::new(deps.decisions);
    let proposal = proposal_of(saved, rule);
    let key = proposal.key.clone();
    let (answer, asked) = decided_answer(deps, jev.as_ref(), proposal, &neighbours, &shown).await?;
    let context = NewLessonContext {
        source: saved.candidate.source.clone(),
        source_turn_id: saved.candidate.operator_turn_id,
        max_chars: deps.settings.max_chars,
        attempt_id: answer.attempt_id,
    };
    let verdict = relate::resolve(&answer, &neighbours, &shown, &context);
    if let (Some(jev), Some(asked)) = (jev.as_ref(), asked.as_ref()) {
        relate_pick::note_verdict(jev, (&answer, asked), &verdict, &key, &neighbours).await;
    }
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
const EFFECTS_WAIT: Duration = Duration::from_secs(5);

static PROD_ANSWERS: std::sync::LazyLock<Remembered<ProposalSource, bool>> =
    std::sync::LazyLock::new(|| Remembered::new(PROD_ANSWERS_KEPT));

async fn closing_reply(deps: &ProposerDeps<'_>, turn: i64) -> Result<Option<String>, String> {
    let mut answers = deps
        .persist
        .turn_answers(&[turn])
        .await
        .map_err(|e| e.to_string())?;
    Ok(answers.remove(&turn))
}

async fn is_prod_message(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
) -> Result<Option<bool>, String> {
    let candidate = &saved.candidate;
    if candidate.source.verdict_id().is_none() {
        return Ok(Some(false));
    }
    let Some(message) = candidate.correcting_message.as_deref() else {
        return Ok(Some(false));
    };
    let decider = deps
        .decisions
        .and_then(|env| env.decider(prod_point::POINT));
    let answerer = decider
        .as_ref()
        .map(|decider| decider.answerer(prod_point::QUESTION_SET));
    let known = answerer
        .as_ref()
        .and_then(|by| PROD_ANSWERS.get(by, &candidate.source));
    if known.is_some() {
        return Ok(known);
    }
    let reply = closing_reply(deps, candidate.operator_turn_id).await?;
    let reply = reply.as_deref();
    let earlier = match &decider {
        Some(decider) if decider.applies() => unusable_answers(deps, message, reply).await?,
        _ => UnusableAnswers::default(),
    };
    if earlier.waits {
        return Ok(None);
    }
    let subject = DecisionSubject {
        session_id: Some(candidate.session_id),
        operator_turn_id: Some(candidate.operator_turn_id),
        ..DecisionSubject::default()
    };
    match prod_point::detect(decider.as_ref(), message, reply, subject).await {
        Nudge::Decided(is_prod) => {
            if let Some(by) = &answerer {
                PROD_ANSWERS.put(by, candidate.source.clone(), is_prod);
            }
            Ok(Some(is_prod))
        }
        Nudge::UnusableAnswer if earlier.for_three_days => Ok(Some(prod_point::is_prod(message))),
        Nudge::UnusableAnswer | Nudge::NoAnswer => Ok(None),
    }
}

async fn unusable_answers(
    deps: &ProposerDeps<'_>,
    message: &str,
    reply: Option<&str>,
) -> Result<UnusableAnswers, String> {
    deps.persist
        .lessons()
        .unusable_answers_to(prod_point::POINT, &prod_point::state(message, reply))
        .await
        .map_err(|e| e.to_string())
}

async fn confirm_the_nudge_answer(deps: &ProposerDeps<'_>, saved: &SavedProposal, is_prod: bool) {
    let Some(verdict) = saved.candidate.source.verdict_id() else {
        return;
    };
    let receipt = format!("lesson_proposal:{verdict}");
    let used = prod_point::used(saved.candidate.operator_turn_id, is_prod, receipt);
    trace::settled_within(deps.persist, EFFECTS_WAIT).await;
    if let Err(error) = trace::confirm(deps.persist, &[used]).await {
        tracing::warn!(%error, verdict, "the use of a nudge answer could not be recorded");
    }
}

async fn left_open(deps: &ProposerDeps<'_>, saved: &SavedProposal) -> Result<WriteOutcome, String> {
    deps.persist
        .lessons()
        .leave_lesson_proposal_open(&saved.candidate.source)
        .await
        .map_err(|e| e.to_string())?;
    Ok(WriteOutcome::AwaitingAnswer)
}

pub async fn apply_saved(
    deps: &ProposerDeps<'_>,
    saved: &SavedProposal,
) -> Result<WriteOutcome, String> {
    let answered = is_prod_message(deps, saved).await?;
    let prod = match answered {
        Some(is_prod) => is_prod,
        None if wants_relation(deps, saved, false).is_some() => {
            return left_open(deps, saved).await;
        }
        None => false,
    };
    deps.persist
        .lessons()
        .touch_lesson_proposal(&saved.candidate.source)
        .await
        .map_err(|e| e.to_string())?;
    let rule = wants_relation(deps, saved, prod);
    let embedded = embedding_for_rule(deps.embedding, rule.as_deref()).await;
    if let (Some(rule), Some(embedded), Some(_)) = (
        rule.as_deref(),
        &embedded,
        saved.candidate.source.finish_check_turn_id(),
    ) {
        return finish_checks::apply(deps, saved, rule, embedded).await;
    }
    let verdict = match (rule.as_deref(), &embedded) {
        (Some(rule), Some(embedded)) => Some(related_verdict(deps, saved, rule, embedded).await?),
        _ => None,
    };
    let stored_embedding = match verdict.as_ref().and_then(WriteTimeVerdict::replacement) {
        Some(replacement) => embedding_for_rule(deps.embedding, Some(replacement)).await,
        None => embedded,
    };
    let decision = write::Decision {
        prod,
        candidate: &saved.candidate,
        proposed: &saved.proposed,
        embedding: stored_embedding.as_ref(),
        verdict: verdict.as_ref(),
        model: &saved.model,
        cost_usd: saved.cost_usd,
        generation_id: saved.generation_id.as_deref(),
        similar: &saved.similar,
    };
    let outcome = write::decide(deps.persist, deps.settings, deps.decisions, &decision)
        .await
        .map_err(|e| e.to_string())?;
    let decided_it = wants_relation(deps, saved, false).is_some();
    if let Some(is_prod) = answered.filter(|_| decided_it && outcome.is_stored()) {
        confirm_the_nudge_answer(deps, saved, is_prod).await;
    }
    Ok(outcome)
}
