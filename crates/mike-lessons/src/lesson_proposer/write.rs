use crate::store::persistence::lessons_repo::LessonsPersist as _;
use serde_json::Value;

use crate::lesson_shape::{Assessment, assess};
use crate::llm::decisions::env::DecisionEnv;
use crate::store::persistence::PersistError;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons::kept_proposals::CoveredProposal;
use crate::store::persistence::lessons::placement::PlacementWrite;
use crate::store::persistence::lessons::proposals::{
    CorrectionCandidate, EvidenceWrite, NewCandidateLesson, ProposalError,
};
use crate::store::persistence::lessons::write_time::NewSkippedDuplicate;

use super::ProposerSettings;
use super::dedupe::Embedded;
use super::prompt::ProposedLesson;
use super::relate::{WriteAction, WriteTimeVerdict};
use super::shape_gate;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteOutcome {
    EvidenceOnly,
    AwaitingEmbedding,
    SessionHasNoProject,
    AwaitingRepeat,
    AwaitingAnswer,
    Created { lesson_id: i64, promoted: bool },
    Reinforced { lesson_id: i64, promoted: bool },
}

impl WriteOutcome {
    pub fn is_stored(&self) -> bool {
        matches!(
            self,
            Self::EvidenceOnly | Self::Created { .. } | Self::Reinforced { .. }
        )
    }
}

pub struct Decision<'a> {
    pub prod: bool,
    pub candidate: &'a CorrectionCandidate,
    pub proposed: &'a ProposedLesson,
    pub embedding: Option<&'a Embedded>,
    pub verdict: Option<&'a WriteTimeVerdict>,
    pub model: &'a str,
    pub cost_usd: Option<f64>,
    pub generation_id: Option<&'a str>,
    pub similar: &'a Value,
}

pub fn accepted_rule(proposed: &ProposedLesson, prod: bool) -> Option<&str> {
    if prod {
        return None;
    }
    proposed.generalising_rule()
}

impl Decision<'_> {
    fn evidence(&self, lesson_id: Option<i64>) -> EvidenceWrite<'_> {
        EvidenceWrite {
            source: self.candidate.source.clone(),
            operator_turn_id: self.candidate.operator_turn_id,
            lesson_id,
            similar: self.similar,
            model: self.model,
            cost_usd: self.cost_usd,
            generation_id: self.generation_id,
            reason: &self.proposed.reason,
        }
    }

    fn accepted_rule(&self) -> Option<&str> {
        accepted_rule(self.proposed, self.prod)
    }
}

const NOT_EXAMINED_REASON: &str = "confidence below threshold; not sent to the proposer";
const NOT_EXAMINED_MODEL: &str = "none";

pub async fn record_low_confidence_evidence(
    persist: &PersistHandle,
    candidate: &CorrectionCandidate,
) -> Result<WriteOutcome, PersistError> {
    let empty = Value::Array(Vec::new());
    let evidence = EvidenceWrite {
        source: candidate.source.clone(),
        operator_turn_id: candidate.operator_turn_id,
        lesson_id: None,
        similar: &empty,
        model: NOT_EXAMINED_MODEL,
        cost_usd: None,
        generation_id: None,
        reason: NOT_EXAMINED_REASON,
    };
    record_only(persist, evidence).await
}

async fn record_only(
    persist: &PersistHandle,
    evidence: EvidenceWrite<'_>,
) -> Result<WriteOutcome, PersistError> {
    let recorded = persist.lessons().record_evidence(evidence).await?;
    Ok(recorded.map_or(WriteOutcome::SessionHasNoProject, |_| {
        WriteOutcome::EvidenceOnly
    }))
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn decide_and_write(
    persist: &PersistHandle,
    settings: &ProposerSettings,
    decision: &Decision<'_>,
) -> Result<WriteOutcome, PersistError> {
    decide(persist, settings, None, decision).await
}

pub async fn decide(
    persist: &PersistHandle,
    settings: &ProposerSettings,
    decisions: Option<&DecisionEnv>,
    decision: &Decision<'_>,
) -> Result<WriteOutcome, PersistError> {
    if !decision.candidate.is_confident(settings.min_confidence) {
        return record_only(persist, decision.evidence(None)).await;
    }

    let Some(rule) = decision.accepted_rule() else {
        return record_only(persist, decision.evidence(None)).await;
    };

    if let Some(WriteAction::Skip { target }) = decision.verdict.map(|v| &v.action) {
        return skip(persist, settings, decision, rule, *target).await;
    }

    if let Some(WriteAction::Discard { covered_by }) = decision.verdict.map(|v| &v.action) {
        return keep_as_covered(persist, decision, rule, covered_by).await;
    }

    let Some(embedded) = decision.embedding else {
        return Ok(WriteOutcome::AwaitingEmbedding);
    };

    create(persist, settings, decisions, decision, (rule, embedded)).await
}

async fn keep_as_covered(
    persist: &PersistHandle,
    decision: &Decision<'_>,
    rule: &str,
    covered_by: &str,
) -> Result<WriteOutcome, PersistError> {
    let reason = format!(
        "not stored, already covered by {covered_by}: {}",
        decision.proposed.reason
    );
    let mut evidence = decision.evidence(None);
    evidence.reason = &reason;
    let covered = CoveredProposal {
        kind: &decision.proposed.kind,
        text: rule,
        session_db_id: decision.candidate.session_id,
        embedding: decision
            .embedding
            .map(|e| (e.vector.as_slice(), e.model.as_str())),
        covered_by,
        reason: decision
            .verdict
            .map_or(reason.as_str(), |v| v.placement.reason.as_str()),
    };
    let kept = persist
        .lessons()
        .keep_covered_proposal(covered, evidence)
        .await?;
    Ok(kept.map_or(WriteOutcome::SessionHasNoProject, |_| {
        WriteOutcome::EvidenceOnly
    }))
}

async fn skip(
    persist: &PersistHandle,
    settings: &ProposerSettings,
    decision: &Decision<'_>,
    rule: &str,
    target: i64,
) -> Result<WriteOutcome, PersistError> {
    let Some(relation) = decision.verdict.and_then(|v| v.relations.first()) else {
        return Err(PersistError::DataInvariant(format!(
            "skip decision for lesson {target} carries no relation"
        )));
    };
    let candidate = decision.candidate;
    let duplicate = persist
        .lessons()
        .record_skipped_duplicate(
            NewSkippedDuplicate {
                kind: &decision.proposed.kind,
                text: rule,
                source_turn_id: candidate.operator_turn_id,
                session_db_id: candidate.session_id,
                embedding: decision
                    .embedding
                    .map(|e| (e.vector.as_slice(), e.model.as_str())),
                target_id: target,
                model: decision.model,
                relation,
            },
            decision.evidence(None),
        )
        .await?;
    if duplicate.is_none() {
        return Ok(WriteOutcome::SessionHasNoProject);
    }
    let promoted = maybe_promote(persist, settings, target).await?;
    Ok(WriteOutcome::Reinforced {
        lesson_id: target,
        promoted,
    })
}

async fn create(
    persist: &PersistHandle,
    settings: &ProposerSettings,
    decisions: Option<&DecisionEnv>,
    decision: &Decision<'_>,
    (rule, embedded): (&str, &Embedded),
) -> Result<WriteOutcome, PersistError> {
    let candidate = decision.candidate;
    let text = decision
        .verdict
        .and_then(WriteTimeVerdict::replacement)
        .unwrap_or(rule);
    let shape = shape_at_write(decisions, text, settings.max_chars);
    let relations = decision.verdict.map_or(&[][..], |v| v.relations.as_slice());
    let placement = decision.verdict.map(|v| PlacementWrite {
        home: v.placement.home.code(),
        covered_by: v.placement.covered_by.as_deref(),
        reason: &v.placement.reason,
    });
    let created = persist
        .lessons()
        .create_candidate_lesson(
            NewCandidateLesson {
                kind: &decision.proposed.kind,
                text,
                source_turn_id: candidate.operator_turn_id,
                session_db_id: candidate.session_id,
                request_id: None,
                embedding: &embedded.vector,
                embedding_model: &embedded.model,
                shape: shape.as_ref(),
                relations,
                placement,
                from_finds: None,
            },
            decision.evidence(None),
        )
        .await?;
    let Some(lesson_id) = created else {
        return Ok(WriteOutcome::SessionHasNoProject);
    };
    let promoted = maybe_promote(persist, settings, lesson_id).await?;
    Ok(WriteOutcome::Created {
        lesson_id,
        promoted,
    })
}

pub(super) fn shape_at_write(
    decisions: Option<&DecisionEnv>,
    text: &str,
    max_chars: usize,
) -> Option<Assessment> {
    let assessment = assess(text, None, max_chars);
    let waits = shape_gate::waits_for_an_answer(decisions, None, &assessment);
    (!waits).then_some(assessment)
}

const WAITING_BATCH: i64 = 50;

pub async fn promote_waiting(
    persist: &PersistHandle,
    settings: &ProposerSettings,
) -> Result<u64, PersistError> {
    let waiting = persist
        .lessons()
        .waiting_judge_candidates(settings.auto_promote_min_evidence, WAITING_BATCH)
        .await?;
    let mut promoted = 0;
    for lesson_id in waiting {
        if maybe_promote(persist, settings, lesson_id).await? {
            promoted += 1;
        }
    }
    Ok(promoted)
}

pub(super) async fn maybe_promote(
    persist: &PersistHandle,
    settings: &ProposerSettings,
    lesson_id: i64,
) -> Result<bool, PersistError> {
    if settings.auto_promote_min_evidence <= 0 {
        return Ok(false);
    }
    if !persist.lessons().lesson_shape_is_settled(lesson_id).await? {
        return Ok(false);
    }
    let count = persist
        .lessons()
        .count_promotion_evidence(lesson_id)
        .await?;
    if count < settings.auto_promote_min_evidence {
        return Ok(false);
    }
    match persist
        .lessons()
        .approve_lesson_candidate(lesson_id, None, "judge")
        .await
    {
        Ok(()) => Ok(true),
        Err(ProposalError::NotPending | ProposalError::NotFound) => Ok(false),
        Err(ProposalError::Persist(e)) => Err(e),
    }
}
