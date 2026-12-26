use crate::store::persistence::lessons_repo::LessonsPersist as _;
use serde_json::json;

use super::adjudication::{run_adjudicated_pair, run_rule_based_pair};
use super::decide::{self, Cite, Decided, DecidedBy, PairDecision, cite_of, cited_as};
use super::evidence::{EvidenceBundle, EvidenceBundleParams};
use super::rules::find_resolution_supersession;
use super::{
    DETECTOR_VERSION, DetectedRelation, LessonRelationsError, METHOD_ADJUDICATED,
    METHOD_ARTIFACT_REFERENCE, NoAnswer, PairOutcome, RelationJudge, STATUS_CONTESTED,
    STATUS_PROPOSED,
};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lesson_relations::{CandidateLessonPair, LessonRelationDraft};

#[derive(serde::Serialize)]
struct ArtifactReferenceEvidence<'a> {
    #[serde(flatten)]
    bundle: &'a EvidenceBundle,
    citation_quote: &'a str,
    citation_char_start: usize,
    citation_char_end: usize,
}

#[derive(serde::Serialize)]
struct AdjudicatedEvidence<'a> {
    #[serde(flatten)]
    bundle: &'a EvidenceBundle,
    proposer_quoted_evidence: &'a [String],
}

pub async fn detect_one_pair(
    persist: &PersistHandle,
    judge: &impl RelationJudge,
    pair: &CandidateLessonPair,
    dry_run: bool,
) -> Result<PairOutcome, LessonRelationsError> {
    let decided = match judge.jev() {
        Some(jev) => match decide::decide(jev, pair).await {
            Decided::Answered(decision, by) => {
                return apply_decision(persist, jev, pair, (decision, by), dry_run).await;
            }
            other => other,
        },
        None => Decided::NotUsed,
    };
    if decided == Decided::NotUsed
        && let Some(citation) = cite_of(pair).filter(|cite| cite.certain)
        && let PairDecision::Cites {
            cite,
            from_lesson_id,
            to_lesson_id,
            kind,
        } = cited_as(&citation, None, pair)
    {
        let citation = Citation {
            cite,
            ends: (from_lesson_id, to_lesson_id),
            kind,
            by: DecidedBy::default(),
        };
        return insert_artifact_reference(persist, pair, &citation, dry_run)
            .await
            .map(PairOutcome::Related);
    }

    if let Some((from_lesson_id, to_lesson_id)) = find_resolution_supersession(pair) {
        return run_rule_based_pair(persist, judge, pair, from_lesson_id, to_lesson_id, dry_run)
            .await;
    }

    let (bundle, proposal, verdict) = match run_adjudicated_pair(judge, pair).await {
        Ok(Some(judged)) => judged,
        Ok(None) => return Ok(PairOutcome::NoRelation),
        Err(NoAnswer) => return Ok(PairOutcome::Unanswered),
    };

    let adjudicator_agrees =
        super::claim_stands(&verdict, proposal.from_lesson_id, proposal.to_lesson_id);
    let status = if adjudicator_agrees {
        STATUS_PROPOSED
    } else {
        STATUS_CONTESTED
    };
    let evidence_json = serde_json::to_value(AdjudicatedEvidence {
        bundle: &bundle,
        proposer_quoted_evidence: &proposal.quoted_evidence,
    })
    .unwrap_or_else(|_| json!({}));

    let detected = DetectedRelation {
        from_lesson_id: proposal.from_lesson_id,
        to_lesson_id: proposal.to_lesson_id,
        kind: proposal.kind.clone(),
        status,
    };

    if !dry_run {
        persist
            .lessons()
            .insert_lesson_relation(&LessonRelationDraft {
                from_lesson_id: proposal.from_lesson_id,
                to_lesson_id: proposal.to_lesson_id,
                kind: &proposal.kind,
                method: METHOD_ADJUDICATED,
                status,
                candidate_distance: Some(pair.distance),
                evidence_json,
                proposer_model: Some(judge.proposer_model()),
                proposer_rationale: Some(&proposal.rationale),
                adjudicator_model: Some(judge.adjudicator_model()),
                adjudicator_agrees: Some(adjudicator_agrees),
                adjudicator_rationale: Some(&verdict.rationale),
                detector_version: DETECTOR_VERSION,
                decided_by: None,
            })
            .await?;
    }

    Ok(PairOutcome::Related(detected))
}

async fn apply_decision(
    persist: &PersistHandle,
    jev: &decide::PairJev,
    pair: &CandidateLessonPair,
    decided: (decide::PairDecision, DecidedBy),
    dry_run: bool,
) -> Result<PairOutcome, LessonRelationsError> {
    let (decision, by) = decided;
    match decision {
        decide::PairDecision::Unrelated(_) => Ok(PairOutcome::NoRelation),
        decide::PairDecision::Cites {
            cite,
            from_lesson_id,
            to_lesson_id,
            kind,
        } => {
            let citation = Citation {
                cite,
                ends: (from_lesson_id, to_lesson_id),
                kind,
                by,
            };
            insert_artifact_reference(persist, pair, &citation, dry_run)
                .await
                .map(PairOutcome::Related)
        }
        decide::PairDecision::Relation {
            from_lesson_id,
            to_lesson_id,
            kind,
            probability,
        } => {
            let bundle = EvidenceBundle::build(EvidenceBundleParams {
                lesson_a_id: pair.lesson_a_id,
                lesson_a_text: pair.lesson_a_text.clone(),
                lesson_a_created_at: pair.lesson_a_created_at,
                lesson_b_id: pair.lesson_b_id,
                lesson_b_text: pair.lesson_b_text.clone(),
                lesson_b_created_at: pair.lesson_b_created_at,
                cosine_distance: pair.distance,
            });
            let mut evidence = serde_json::to_value(&bundle).unwrap_or_else(|_| json!({}));
            if let Some(map) = evidence.as_object_mut() {
                by.note_in(map);
                map.insert("jev_probability".to_owned(), json!(probability));
            }
            let rationale =
                format!("The decision model chose {kind} with probability {probability:.2}");
            if !dry_run {
                persist
                    .lessons()
                    .insert_lesson_relation(&LessonRelationDraft {
                        from_lesson_id,
                        to_lesson_id,
                        kind,
                        method: METHOD_ADJUDICATED,
                        status: STATUS_PROPOSED,
                        candidate_distance: Some(pair.distance),
                        evidence_json: evidence,
                        proposer_model: Some(jev.model()),
                        proposer_rationale: Some(&rationale),
                        adjudicator_model: None,
                        adjudicator_agrees: None,
                        adjudicator_rationale: None,
                        detector_version: DETECTOR_VERSION,
                        decided_by: None,
                    })
                    .await?;
            }
            Ok(PairOutcome::Related(DetectedRelation {
                from_lesson_id,
                to_lesson_id,
                kind: kind.to_owned(),
                status: STATUS_PROPOSED,
            }))
        }
    }
}

struct Citation {
    cite: Cite,
    ends: (i64, i64),
    kind: &'static str,
    by: DecidedBy,
}

async fn insert_artifact_reference(
    persist: &PersistHandle,
    pair: &CandidateLessonPair,
    Citation {
        cite: citation,
        ends: (from_lesson_id, to_lesson_id),
        kind,
        by,
    }: &Citation,
    dry_run: bool,
) -> Result<DetectedRelation, LessonRelationsError> {
    let bundle = EvidenceBundle::build(EvidenceBundleParams {
        lesson_a_id: pair.lesson_a_id,
        lesson_a_text: pair.lesson_a_text.clone(),
        lesson_a_created_at: pair.lesson_a_created_at,
        lesson_b_id: pair.lesson_b_id,
        lesson_b_text: pair.lesson_b_text.clone(),
        lesson_b_created_at: pair.lesson_b_created_at,
        cosine_distance: pair.distance,
    });
    let mut evidence_json = serde_json::to_value(ArtifactReferenceEvidence {
        bundle: &bundle,
        citation_quote: &citation.quote,
        citation_char_start: citation.char_start,
        citation_char_end: citation.char_end,
    })
    .unwrap_or_else(|_| json!({}));
    if let Some(evidence) = evidence_json.as_object_mut() {
        by.note_in(evidence);
    }
    let rationale = format!(
        "lesson {} explicitly cites lesson {}: {:?}",
        citation.from_lesson_id, citation.to_lesson_id, citation.quote
    );

    let detected = DetectedRelation {
        from_lesson_id: *from_lesson_id,
        to_lesson_id: *to_lesson_id,
        kind: (*kind).to_owned(),
        status: STATUS_PROPOSED,
    };

    if !dry_run {
        persist
            .lessons()
            .insert_lesson_relation(&LessonRelationDraft {
                from_lesson_id: *from_lesson_id,
                to_lesson_id: *to_lesson_id,
                kind,
                method: METHOD_ARTIFACT_REFERENCE,
                status: STATUS_PROPOSED,
                candidate_distance: Some(pair.distance),
                evidence_json,
                proposer_model: None,
                proposer_rationale: Some(&rationale),
                adjudicator_model: None,
                adjudicator_agrees: None,
                adjudicator_rationale: None,
                detector_version: DETECTOR_VERSION,
                decided_by: None,
            })
            .await?;
    }

    Ok(detected)
}
