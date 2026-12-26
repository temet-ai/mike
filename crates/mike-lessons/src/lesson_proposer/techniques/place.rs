use serde_json::json;

use super::compare::{self, Near, Standing};
use super::refusal::Refusal;
use super::{Next, TechniqueReport, reserve, turn_down};
use crate::lesson_proposer::dedupe::{self, Embedded};
use crate::lesson_proposer::finish_checks::compare::{MAX_DISTANCE, NEAREST};
use crate::lesson_proposer::{ProposerDeps, guidance};
use crate::lesson_shape::assess;
use crate::llm::LlmError;
use crate::store::persistence::PersistError;
use crate::store::persistence::lessons::proposals::worked_examples::{
    NearSearch, NewExample, SavedExample,
};
use crate::store::persistence::lessons::write_time::PlannedRelation;
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const WAITING_BATCH: i64 = 20;
const MOST_TRIES: i32 = 8;

#[derive(Debug, thiserror::Error)]
enum PlaceError {
    #[error("the day's calls are spent")]
    Budget,
    #[error("{0}")]
    Failed(String),
}

impl From<PersistError> for PlaceError {
    fn from(error: PersistError) -> Self {
        Self::Failed(error.to_string())
    }
}

impl From<LlmError> for PlaceError {
    fn from(error: LlmError) -> Self {
        if error.is_refusal() {
            return Self::Budget;
        }
        Self::Failed(error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Placed {
    Created,
    Backed,
    TurnedDown(Refusal),
}

pub(super) async fn waiting(deps: &ProposerDeps<'_>, report: &mut TechniqueReport) -> Next {
    let drafts = match deps
        .persist
        .lessons()
        .pending_worked_drafts(WAITING_BATCH)
        .await
    {
        Ok(drafts) => drafts,
        Err(error) => {
            report.failed(error, "loading the drafts that wait");
            return Next::Stop;
        }
    };
    for saved in drafts {
        if draft(deps, report, saved).await == Next::Stop {
            return Next::Stop;
        }
    }
    Next::Continue
}

pub(super) async fn draft(
    deps: &ProposerDeps<'_>,
    report: &mut TechniqueReport,
    mut saved: SavedExample,
) -> Next {
    match settle(deps, &mut saved).await {
        Ok(Placed::Created) => report.created += 1,
        Ok(Placed::Backed) => report.backed += 1,
        Ok(Placed::TurnedDown(refusal)) => {
            return turn_down(deps, report, &saved, &refusal).await;
        }
        Err(PlaceError::Budget) => {
            report.budget_exhausted = true;
            return Next::Stop;
        }
        Err(PlaceError::Failed(error)) => {
            report.failed(&error, "placing a draft");
            return put_off(deps, report, &saved).await;
        }
    }
    Next::Continue
}

async fn put_off(
    deps: &ProposerDeps<'_>,
    report: &mut TechniqueReport,
    saved: &SavedExample,
) -> Next {
    match deps
        .persist
        .lessons()
        .put_off_worked_draft(&saved.find)
        .await
    {
        Ok(tries) if tries >= MOST_TRIES => turn_down(deps, report, saved, &Refusal::GivenUp).await,
        Ok(_) => Next::Continue,
        Err(error) => {
            report.failed(error, "putting a draft off");
            Next::Stop
        }
    }
}

async fn standing(
    deps: &ProposerDeps<'_>,
    saved: &mut SavedExample,
    text: &str,
    embedded: &Embedded,
) -> Result<(Standing, String), PlaceError> {
    let project_id = saved.find.project_id;
    let lessons = deps
        .persist
        .lessons()
        .lessons_near_example(NearSearch {
            project_id,
            embedding: &embedded.vector,
            embedding_model: &embedded.model,
            max_distance: MAX_DISTANCE,
            limit: NEAREST,
        })
        .await?;
    let documents = guidance::closest_to_text(deps, project_id, text).await;
    let near = Near {
        lessons: &lessons,
        documents: &documents,
    };
    if near.is_empty() {
        return Ok((Standing::New, saved.draft.reason.clone()));
    }
    let Some(prompt) = compare::render(text, near) else {
        return Ok((Standing::TurnedDown(Refusal::PrivateDetail), String::new()));
    };
    if !reserve(deps, 1).await? {
        return Err(PlaceError::Budget);
    }
    let (answer, usage) = compare::call(deps.llm, &prompt).await?;
    if let Some(cost) = usage.cost_usd {
        *saved.cost_usd.get_or_insert_default() += cost;
    }
    let standing = compare::settle(&answer, near).map_err(PlaceError::Failed)?;
    Ok((standing, answer.reason))
}

fn disagreement(saved: &SavedExample, standing: &Standing, reason: &str) -> Vec<PlannedRelation> {
    let Standing::Disagrees {
        lesson_id,
        distance,
    } = standing
    else {
        return Vec::new();
    };
    vec![PlannedRelation {
        to_lesson_id: *lesson_id,
        kind: "contradicts".to_owned(),
        distance: *distance,
        rationale: reason.to_owned(),
        evidence: json!({
            "worked_turn_id": saved.find.turn_id,
            "worked_request_ids": saved.find.request_ids,
        }),
    }]
}

async fn settle(deps: &ProposerDeps<'_>, saved: &mut SavedExample) -> Result<Placed, PlaceError> {
    let lessons = deps.persist.lessons();
    if !lessons.worked_find_stands(&saved.find).await? {
        return Ok(Placed::TurnedDown(Refusal::MovedOrCorrected));
    }
    let (text, topic) = (saved.draft.text(), saved.draft.topic());
    let embedded = dedupe::embed_rule(deps.embedding, &text)
        .await
        .map_err(|error| PlaceError::Failed(error.to_string()))?;
    let (standing, reason) = standing(deps, saved, &text, &embedded).await?;
    let placed = match &standing {
        Standing::TurnedDown(refusal) => return Ok(Placed::TurnedDown(refusal.clone())),
        Standing::Backs { lesson_id } => lessons
            .back_worked_example(saved, *lesson_id, &reason)
            .await?
            .then_some(Placed::Backed),
        Standing::New | Standing::Disagrees { .. } => lessons
            .create_worked_example(
                saved,
                NewExample {
                    text: &text,
                    topic: &topic,
                    embedding: &embedded.vector,
                    embedding_model: &embedded.model,
                    shape: &assess(&text, Some(&topic), deps.settings.max_chars),
                    disagrees_with: &disagreement(saved, &standing, &reason),
                    reason: &reason,
                },
            )
            .await?
            .map(|_| Placed::Created),
    };
    placed.ok_or_else(|| PlaceError::Failed("the find or its example changed meanwhile".to_owned()))
}
