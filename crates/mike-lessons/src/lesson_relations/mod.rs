use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
pub mod evidence;

pub mod adjudication;
pub mod decide;
pub mod detection;
pub mod items;
pub mod reranked;
pub mod rules;
pub mod schema;

#[cfg(test)]
pub mod detection_tests;
#[cfg(test)]
mod no_answer_tests;
#[cfg(test)]
pub mod reranked_tests;

pub use reranked::run_detection_on_reranked;

use crate::llm::{LlmError, OpenRouterClient};
use crate::store::persistence::PersistError;
pub use schema::RelationPrompts;
use schema::{AdjudicatorVerdict, ProposerVerdict, adjudicator_schema, proposer_schema};

#[cfg(test)]
mod prompt_tests;

pub const DETECTOR_VERSION: &str = "lesson-relations-v2";

pub const KIND_SUPERSEDES: &str = "supersedes";
pub const KIND_REFINES: &str = "refines";
pub const KIND_RECURS: &str = "recurs";
pub const KIND_CONTRADICTS: &str = "contradicts";

pub const METHOD_DECLARED: &str = "declared";
pub const METHOD_ARTIFACT_REFERENCE: &str = "artifact_reference";
pub const METHOD_ADJUDICATED: &str = "adjudicated";

pub const STATUS_CONFIRMED: &str = "confirmed";
pub const STATUS_PROPOSED: &str = "proposed";
pub const STATUS_CONTESTED: &str = "contested";

const PAIRS_PER_MARK: usize = 20;

#[derive(Debug, thiserror::Error)]
pub enum LessonRelationsError {
    #[error("proposer and adjudicator must use different models; both resolved to {0:?}")]
    SameModel(String),

    #[error("persistence error: {0}")]
    Persist(#[from] PersistError),
}

pub fn assert_models_differ(
    proposer_model: &str,
    adjudicator_model: &str,
) -> Result<(), LessonRelationsError> {
    if proposer_model == adjudicator_model {
        Err(LessonRelationsError::SameModel(proposer_model.to_string()))
    } else {
        Ok(())
    }
}

pub struct ModelParticipant<'a> {
    pub client: &'a OpenRouterClient,
    pub model: &'a str,
}

pub trait RelationJudge {
    fn propose(
        &self,
        prompt: &str,
    ) -> impl std::future::Future<Output = Result<ProposerVerdict, LlmError>>;
    fn adjudicate(
        &self,
        prompt: &str,
    ) -> impl std::future::Future<Output = Result<AdjudicatorVerdict, LlmError>>;

    fn proposer_model(&self) -> &str;
    fn adjudicator_model(&self) -> &str;

    fn jev(&self) -> Option<&decide::PairJev> {
        None
    }
}

pub struct ModelPairJudge<'a> {
    pub proposer: &'a ModelParticipant<'a>,
    pub adjudicator: &'a ModelParticipant<'a>,
    pub prompts: &'a RelationPrompts,
}

impl RelationJudge for ModelPairJudge<'_> {
    async fn propose(&self, prompt: &str) -> Result<ProposerVerdict, LlmError> {
        let system = &self.prompts.proposer;
        self.proposer
            .client
            .verdict::<ProposerVerdict>(system, prompt, proposer_schema())
            .await
    }

    async fn adjudicate(&self, prompt: &str) -> Result<AdjudicatorVerdict, LlmError> {
        let system = &self.prompts.adjudicator;
        self.adjudicator
            .client
            .verdict::<AdjudicatorVerdict>(system, prompt, adjudicator_schema())
            .await
    }

    fn proposer_model(&self) -> &str {
        self.proposer.model
    }

    fn adjudicator_model(&self) -> &str {
        self.adjudicator.model
    }
}

pub fn claim_stands(verdict: &AdjudicatorVerdict, from_lesson_id: i64, to_lesson_id: i64) -> bool {
    verdict.holds
        && verdict.from_lesson_id == from_lesson_id
        && verdict.to_lesson_id == to_lesson_id
}

#[derive(Debug, Clone)]
pub struct DetectedRelation {
    pub from_lesson_id: i64,
    pub to_lesson_id: i64,
    pub kind: String,
    pub status: &'static str,
}

#[derive(Debug, Clone)]
pub enum PairOutcome {
    Related(DetectedRelation),
    NoRelation,
    Unanswered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoAnswer;

#[derive(Debug, Clone, Default)]
pub struct DetectionReport {
    pub candidate_pairs_considered: usize,
    pub relations: Vec<DetectedRelation>,
}

#[derive(Debug, Clone, Copy)]
pub struct CandidateScope<'a> {
    pub model: &'a str,
    pub distance_threshold: f64,
}

pub async fn run_detection(
    persist: &crate::store::persistence::PersistHandle,
    judge: &impl RelationJudge,
    distance_threshold: f64,
    project_ids: &[i64],
    dry_run: bool,
    already_handled: &[(i64, i64)],
) -> Result<DetectionReport, LessonRelationsError> {
    let Some(embedder) = persist.knowledge().current_semantic_embedder().await? else {
        return Ok(DetectionReport::default());
    };
    let scope = CandidateScope {
        model: &embedder.model,
        distance_threshold,
    };
    run_detection_on_model(persist, judge, scope, project_ids, dry_run, already_handled).await
}

pub async fn run_detection_on_model(
    persist: &crate::store::persistence::PersistHandle,
    judge: &impl RelationJudge,
    scope: CandidateScope<'_>,
    project_ids: &[i64],
    dry_run: bool,
    already_handled: &[(i64, i64)],
) -> Result<DetectionReport, LessonRelationsError> {
    let mut report = DetectionReport::default();

    for &project_id in project_ids {
        if !dry_run {
            persist
                .lessons()
                .release_stale_adjudications(project_id, DETECTOR_VERSION)
                .await?;
        }
        let pairs = persist
            .lessons()
            .find_candidate_relation_pairs(project_id, scope.distance_threshold, scope.model)
            .await?;
        let pairs: Vec<_> = pairs
            .into_iter()
            .filter(|pair| !already_handled.contains(&(pair.lesson_a_id, pair.lesson_b_id)))
            .collect();
        report.candidate_pairs_considered += pairs.len();

        for group in pairs.chunks(PAIRS_PER_MARK) {
            let mut unrelated = Vec::new();
            for pair in group {
                match detection::detect_one_pair(persist, judge, pair, dry_run).await? {
                    PairOutcome::Related(detected) => {
                        debug_assert_relation_invariants(&detected);
                        report.relations.push(detected);
                    }
                    PairOutcome::NoRelation => unrelated.push(pair),
                    PairOutcome::Unanswered => {}
                }
            }
            if !dry_run {
                persist
                    .lessons()
                    .record_unrelated_lesson_pairs(&unrelated)
                    .await?;
            }
        }
    }

    Ok(report)
}

fn debug_assert_relation_invariants(detected: &DetectedRelation) {
    debug_assert_ne!(
        detected.from_lesson_id, detected.to_lesson_id,
        "a lesson relation must not point a lesson at itself"
    );
    debug_assert!(
        !detected.kind.is_empty(),
        "a lesson relation must carry a non-empty kind"
    );
    debug_assert!(
        matches!(detected.status, STATUS_PROPOSED | STATUS_CONTESTED),
        "a freshly detected relation must be proposed or contested, got {:?}",
        detected.status
    );
}
