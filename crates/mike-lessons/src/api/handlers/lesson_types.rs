use super::*;
use crate::lesson_evidence::author;

#[derive(Debug, Clone, Serialize)]
pub struct LessonDto {
    pub id: i64,
    pub project_id: Option<i64>,
    pub project_path: Option<String>,
    pub kind: String,
    pub text: String,
    pub source_turn_id: Option<i64>,
    pub created_at: String,
    pub expires_at: Option<String>,
    pub topic: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct LessonCreate {
    pub project_path: String,
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub source_turn_id: Option<i64>,
    #[serde(default)]
    pub agent_name: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub supersedes: Option<i64>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub audience: Option<String>,
}

pub const LESSON_KINDS: &[&str] = &["correction", "convention", "warning", "preference"];

pub fn lesson_error(status: StatusCode, error: &str) -> Response {
    (status, Json(serde_json::json!({ "error": error }))).into_response()
}

#[derive(Debug, Clone, Serialize)]
pub struct LessonRelatedSessionDto {
    pub session_id: String,
    pub title: Option<String>,
    pub similarity: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct NearLessonDto {
    pub id: i64,
    pub text: String,
    pub similarity: f64,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NeighbourLessonDto {
    pub id: i64,
    pub session_id: String,
    pub kind: String,
    pub stage: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LessonShapeDto {
    pub finding: &'static str,
    pub detail: String,
    pub chars: usize,
    pub max_chars: usize,
    pub held: bool,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeNext {
    LeftAsRecorded,
    Held,
    ProposerOff,
}

impl LessonShapeDto {
    pub fn from_assessment(
        assessment: &crate::lesson_shape::Assessment,
        max_chars: usize,
        next: ShapeNext,
    ) -> Option<Self> {
        if assessment.is_rule() {
            return None;
        }
        let detail = &assessment.detail;
        let message = match next {
            ShapeNext::LeftAsRecorded => format!(
                "Stored and injected as written, but it reads like a status note: {detail}. mike leaves a recorded lesson as it is. If it is meant as a rule, record it again as one durable rule that supersedes this one; if it only reports what happened, delete it with delete_lesson."
            ),
            ShapeNext::Held => format!(
                "Stored, but held at the raw stage and not injected: {detail}. It is promoted once it is rewritten as one durable rule (the imperative, the trigger, what to do, at most {max_chars} characters). The lesson proposer rewrites it on its next pass, or record a corrected lesson that supersedes this one."
            ),
            ShapeNext::ProposerOff => format!(
                "Stored and injected as written, but it does not read as a rule: {detail}. The lesson proposer is off, so nothing will rewrite it; restate it as one durable rule of at most {max_chars} characters and record that instead."
            ),
        };
        Some(Self {
            finding: assessment.shape.code(),
            detail: assessment.detail.clone(),
            chars: assessment.chars,
            max_chars,
            held: next == ShapeNext::Held,
            message,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct CreateLessonResponse {
    #[serde(flatten)]
    pub lesson: LessonDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<LessonShapeDto>,
    pub related_sessions: Vec<LessonRelatedSessionDto>,
    pub neighbour_lessons: Vec<NeighbourLessonDto>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub near_lessons: Vec<NearLessonDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo_warning: Option<String>,
}

fn validate_lesson_create_shape(body: &LessonCreate) -> Result<(), Box<Response>> {
    if body.project_path.trim().is_empty() {
        return Err(Box::new(lesson_error(
            StatusCode::BAD_REQUEST,
            "`project_path` must be non-empty",
        )));
    }
    if super::lesson_project_guard::ephemeral_project_path(&body.project_path) {
        return Err(Box::new(lesson_error(
            StatusCode::BAD_REQUEST,
            "`project_path` names an ephemeral directory (temp dir, scratchpad, selftest); \
             a test must not write memory into the running system",
        )));
    }
    if !LESSON_KINDS.contains(&body.kind.as_str()) {
        return Err(Box::new(lesson_error(
            StatusCode::BAD_REQUEST,
            "`kind` must be one of correction|convention|warning|preference",
        )));
    }
    if body.text.trim().is_empty() {
        return Err(Box::new(lesson_error(
            StatusCode::BAD_REQUEST,
            "`text` must be non-empty",
        )));
    }
    Ok(())
}

pub fn accepted_audience(body: &mut LessonCreate) -> Result<Option<&'static str>, Box<Response>> {
    let (text, audience) = author::take_audience(&body.text, body.audience.as_deref())
        .map_err(|why| Box::new(lesson_error(StatusCode::BAD_REQUEST, why)))?;
    body.text = text;
    validate_lesson_create_shape(body)?;
    Ok(audience)
}
