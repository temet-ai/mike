use std::time::{Duration, Instant};

use chrono::Utc;
use sqlx::{Postgres, Transaction};

use crate::analysis::{EmbedError, EmbeddingService};
use crate::store::persistence::consolidation_audit::ConsolidationActionRecord;
use crate::store::persistence::lessons::consolidation::LessonVersion;
use crate::store::persistence::lessons::reads::SimilarLessonsQuery;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_work::{Claim, Progress, WaitingLesson};
use crate::store::persistence::{PersistError, PersistHandle};

use super::action_record::promoted_action_record;
use super::vector_repair::valid_vector;

const LESSON_LIMIT: Duration = Duration::from_secs(60);
const PASS_LIMIT: Duration = Duration::from_secs(240);
const NEIGHBOURS: i64 = 3;

#[derive(Debug, Clone, Copy)]
pub struct PassOptions {
    pub dedup_threshold: f32,
    pub batch: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pass {
    Settled { promoted: usize },
    Waiting { promoted: usize, error: String },
    Unreachable { promoted: usize, error: String },
    Dropped,
}

struct EmbeddedLesson {
    lesson: WaitingLesson,
    model: String,
    vector: Vec<f32>,
}

struct Embedded {
    lessons: Vec<EmbeddedLesson>,
    progress: Progress,
    refused: usize,
    outage: Option<Outage>,
}

enum Outage {
    Service(String),
    ThisMachine(String),
}

enum Answer {
    Vector { model: String, vector: Vec<f32> },
    Refused(String),
    Unavailable(String),
    Unreachable(String),
}

pub async fn consolidate_project(
    persist: &PersistHandle,
    embedding: &EmbeddingService,
    claim: &Claim,
    options: PassOptions,
) -> Result<Pass, PersistError> {
    let lessons = persist
        .lessons()
        .eligible_raw_lessons(claim.project_id, options.batch)
        .await?;
    let embedded = embed_lessons(embedding, claim, lessons).await;
    save(persist, claim, options.dedup_threshold, embedded).await
}

async fn embed_lessons(
    embedding: &EmbeddingService,
    claim: &Claim,
    lessons: Vec<WaitingLesson>,
) -> Embedded {
    let started = Instant::now();
    let mut embedded = Embedded {
        lessons: Vec::with_capacity(lessons.len()),
        progress: Progress::of(claim),
        refused: 0,
        outage: None,
    };
    for lesson in lessons {
        if started.elapsed() + LESSON_LIMIT > PASS_LIMIT {
            break;
        }
        match ask(embedding, &lesson.text).await {
            Answer::Vector { model, vector } => {
                embedded.progress.answered(&lesson);
                embedded.lessons.push(EmbeddedLesson {
                    lesson,
                    model,
                    vector,
                });
            }
            Answer::Refused(error) => {
                log_refused(claim.project_id, lesson.id, &error);
                embedded.progress.refuse(&lesson, &error, Utc::now());
                embedded.refused += 1;
            }
            Answer::Unavailable(error) => {
                log_unavailable(claim.project_id, lesson.id, &error);
                embedded
                    .progress
                    .leave_unanswered(&lesson, &error, Utc::now());
                embedded.outage = Some(Outage::Service(error));
                break;
            }
            Answer::Unreachable(error) => {
                log_unreachable(claim.project_id, &error);
                embedded.outage = Some(Outage::ThisMachine(error));
                break;
            }
        }
    }
    embedded
}

async fn ask(embedding: &EmbeddingService, text: &str) -> Answer {
    let text = [text.to_owned()];
    let call = embedding.embed_documents_checked(&text, |_| true);
    match tokio::time::timeout(LESSON_LIMIT, call).await {
        Err(_) => Answer::Unavailable(format!(
            "the embedder gave no answer in {} seconds",
            LESSON_LIMIT.as_secs()
        )),
        Ok(Err(error @ EmbedError::Rejected { .. })) => Answer::Refused(error.to_string()),
        Ok(Err(error @ EmbedError::Unreachable(_))) => Answer::Unreachable(error.to_string()),
        Ok(Err(error)) => Answer::Unavailable(error.to_string()),
        Ok(Ok((config, vectors))) => match vectors.into_iter().next() {
            Some(vector) if valid_vector(&vector, embedding.dim()) => Answer::Vector {
                model: config.model,
                vector,
            },
            Some(vector) => Answer::Unavailable(format!(
                "the embedder answered with {} values that are not a vector of {}",
                vector.len(),
                embedding.dim()
            )),
            None => Answer::Unavailable("the embedder answered without a vector".to_owned()),
        },
    }
}

async fn save(
    persist: &PersistHandle,
    claim: &Claim,
    dedup_threshold: f32,
    embedded: Embedded,
) -> Result<Pass, PersistError> {
    let mut tx = persist.pool().begin().await?;
    if !claim.lock(&mut tx).await? {
        log_dropped(claim.project_id, embedded.lessons.len());
        return Ok(Pass::Dropped);
    }
    let distance_threshold = 1.0_f32 - dedup_threshold;
    let mut actions = Vec::with_capacity(embedded.lessons.len());
    for lesson in &embedded.lessons {
        if let Some(action) = promote(persist, &mut tx, claim, lesson, distance_threshold).await? {
            actions.push(action);
        }
    }
    record_run(persist, &mut tx, &actions).await?;
    let promoted = actions.len();
    let pass = match embedded.outage {
        Some(Outage::Service(error)) => {
            claim.wait(&mut tx, embedded.progress, &error).await?;
            Pass::Waiting { promoted, error }
        }
        Some(Outage::ThisMachine(error)) => {
            claim.hand_back(&mut tx, embedded.progress, &error).await?;
            Pass::Unreachable { promoted, error }
        }
        None => {
            let result = format!("promoted {promoted}, refused {}", embedded.refused);
            claim.settle(&mut tx, embedded.progress, &result).await?;
            Pass::Settled { promoted }
        }
    };
    tx.commit().await?;
    log_saved(claim.project_id, &pass);
    Ok(pass)
}

async fn promote(
    persist: &PersistHandle,
    tx: &mut Transaction<'_, Postgres>,
    claim: &Claim,
    embedded: &EmbeddedLesson,
    distance_threshold: f32,
) -> Result<Option<ConsolidationActionRecord>, PersistError> {
    let lesson = &embedded.lesson;
    let neighbours = persist
        .lessons()
        .find_similar_lessons(
            &mut *tx,
            SimilarLessonsQuery {
                project_id: claim.project_id,
                embedding: &embedded.vector,
                embedding_model: &embedded.model,
                agent_id: lesson.agent_id,
                limit: NEIGHBOURS,
                exclude_id: lesson.id,
            },
        )
        .await?;
    let version = LessonVersion {
        id: lesson.id,
        project_id: claim.project_id,
        revision: lesson.revision,
    };
    let promoted = persist
        .lessons()
        .promote_lesson_to_daily(&mut *tx, version, &embedded.vector, &embedded.model)
        .await?;
    Ok(promoted
        .then(|| promoted_action_record(lesson, distance_threshold, &embedded.model, &neighbours)))
}

async fn record_run(
    persist: &PersistHandle,
    tx: &mut Transaction<'_, Postgres>,
    actions: &[ConsolidationActionRecord],
) -> Result<(), PersistError> {
    if actions.is_empty() {
        return Ok(());
    }
    let lessons = persist.lessons();
    let run = lessons
        .start_consolidation_run(&mut *tx, "session", "schedule")
        .await?;
    lessons
        .record_consolidation_actions(&mut *tx, run, actions)
        .await?;
    lessons
        .finish_consolidation_run(&mut *tx, run, "completed", None)
        .await
}

fn log_refused(project_id: i64, lesson_id: i64, error: &str) {
    tracing::warn!(
        project_id,
        lesson_id,
        error,
        "lesson_consolidation: the embedder refused a lesson; the project's other lessons go on"
    );
}

fn log_unavailable(project_id: i64, lesson_id: i64, error: &str) {
    tracing::warn!(
        project_id,
        lesson_id,
        error,
        "lesson_consolidation: no usable answer from the embedder; the project waits"
    );
}

fn log_unreachable(project_id: i64, error: &str) {
    tracing::warn!(
        project_id,
        error,
        "lesson_consolidation: this machine cannot reach the embedder; the project goes back for another"
    );
}

fn log_dropped(project_id: i64, embedded: usize) {
    tracing::info!(
        project_id,
        embedded,
        "lesson_consolidation: the claim is no longer ours; result dropped"
    );
}

fn log_saved(project_id: i64, pass: &Pass) {
    tracing::info!(project_id, ?pass, "lesson_consolidation: pass saved");
}

#[cfg(test)]
#[path = "session_consolidation_model_tests.rs"]
mod model_tests;
