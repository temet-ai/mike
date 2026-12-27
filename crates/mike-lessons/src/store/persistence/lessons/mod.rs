pub mod audience;
pub mod cases;
pub mod changes;
pub mod consolidation;
pub mod detail;
pub mod filing;
mod fit_trials;
pub mod harvest_runs;
pub mod injectable;
pub mod kept_proposals;
pub mod maintenance_budget;
#[cfg(test)]
pub mod maintenance_budget_tests;
#[cfg(test)]
#[path = "other_model_tests.rs"]
mod other_model_tests;
pub mod outcomes;
pub mod placement;
pub mod placement_proposals;
pub mod proposals;
#[cfg(test)]
pub mod proposals_tests;
pub mod reads;
pub mod repeats;
pub mod retention;
pub mod selection;
mod selection_evidence;
pub mod shape;
pub mod shape_apply;
pub mod shared_coverage;
#[cfg(test)]
pub mod situation_test_fixture;
pub mod situations;
pub mod skill_coverage;
pub mod skill_draft_eval;
pub mod skill_drafts;
pub mod skill_live;
pub mod skill_review;
pub mod skill_review_detail;
pub mod skill_review_writes;
pub mod skill_verdicts;
pub mod topic_merges;
pub mod topics;
pub mod unusable_answers;
pub mod vector_repair;
pub mod vectors;
pub mod write_time;
pub mod writes;

pub use cases::{LessonCase, LessonCases};
pub use detail::{LessonDecision, LessonEvidenceRow, LessonInjectionSummary};
pub use injectable::{ChangeMark, InjectableLessonRow};
pub use outcomes::{LessonOutcome, LessonRetirement};

#[derive(sqlx::FromRow)]
pub struct LessonRow {
    pub id: i64,
    pub project_id: Option<i64>,
    pub project_path: Option<String>,
    pub kind: String,
    pub text: String,
    pub agent_id: Option<i64>,
    pub stage: String,
    pub source_turn_id: Option<i64>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
    pub topic: Option<String>,
}

pub struct LessonInsertRow {
    pub id: i64,
    #[allow(dead_code)]
    pub uuid: uuid::Uuid,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub struct NewLessonWrite<'a> {
    pub project_id: i64,
    pub kind: &'a str,
    pub text: &'a str,
    pub topic: Option<&'a str>,
    pub source_turn_id: Option<i64>,
    pub agent_id: Option<i64>,
    pub session_db_id: Option<i64>,
    pub request_id: Option<i64>,
}

pub struct SimilarLesson {
    pub id: i64,
    pub uuid: uuid::Uuid,
    pub text: String,
    pub distance: f32,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct LessonCandidateRow {
    pub id: i64,
    pub project_id: Option<i64>,
    pub project_path: Option<String>,
    pub kind: String,
    pub text: String,
    pub source: String,
    pub stage: String,
    pub source_turn_id: Option<i64>,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub evidence_count: i64,
    pub find_count: i64,
    pub session_uuid: Option<uuid::Uuid>,
    pub session_title: Option<String>,
    pub turn_closed_at: Option<chrono::DateTime<chrono::Utc>>,
    pub user_prompt: Option<String>,
    pub final_assistant_text: Option<String>,
    pub correcting_message: Option<String>,
    pub found_missing: Option<String>,
    pub carry_runs_given: Option<i32>,
    pub carry_later_findings: Option<i32>,
}
