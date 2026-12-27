use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use super::keys;
use super::subjects::{LessonSubject, subjects};
use crate::lesson_proposer::{
    audience_pass, placement_pick, purpose_pick, relate_pick, shape_gate, topic_pick,
};
use crate::lesson_relations::KIND_SUPERSEDES;
use crate::lesson_relations::decide as relation;
use crate::llm::decisions::trace::{Observation, Seen, observe};
use crate::recall_injector::topic as recall;
use crate::store::persistence::lesson_relations::LessonRelationRow;
use crate::store::persistence::lessons::placement_proposals::PlacementDecision;
use crate::store::persistence::lessons::topic_merges::TopicMergeRow;
use crate::store::persistence::{PersistError, PersistHandle};

pub const OPERATOR: &str = "operator";
pub const SESSION: &str = "session";
pub const VERSION: i32 = 1;

pub const AUTHORED_AUDIENCE: &str = "authored_audience";
pub const AUTHORED_TOPIC: &str = "authored_topic";
pub const TAGGED_TOPIC: &str = "tagged_topic";
pub const OPERATOR_TOPIC: &str = "operator_topic";
pub const DECLARED_REPLACEMENT: &str = "declared_replacement";
pub const OPERATOR_RELATION: &str = "operator_relation";
pub const OPERATOR_RESTORED: &str = "operator_restored";
pub const OPERATOR_PLACEMENT: &str = "operator_placement";
pub const OPERATOR_TOPICS: &str = "operator_topics";
pub const OPERATOR_LESSON_REVIEW: &str = "operator_lesson_review";
pub const OPERATOR_AUDIENCE: &str = "operator_audience";
pub const RECALL_RETRY: &str = "recall_retry";
pub const FILED_AS_GUIDANCE: &str = "filed_as_guidance";
pub const FILED_LATER: &str = "filed_later";
pub const AGENT_DESCRIPTION: &str = "agent_description";
pub const LOGGED_AS_PROGRESS: &str = "logged_as_progress";
pub const FILED_APART: &str = "filed_apart";
pub const TOPIC_TAKEN_OVER: &str = "topic_taken_over";

pub const LESSON_AXIS: &str = "lesson_*";
pub const AUDIENCE_AXIS: &str = "audience_*";
pub const CANDIDATE_AXIS: &str = "candidate_*";
pub const RELATION_AXIS: &str = "relation_*";
pub const TYPED_AXIS: &str = "typed_*";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Known<'a> {
    Is(&'a str),
    IsNot(&'a str),
}

pub struct Said<'a> {
    pub point: &'static str,
    pub axis: &'static str,
    pub item_key: String,
    pub known: Known<'a>,
    pub writer: &'static str,
    pub source: &'static str,
    pub source_key: String,
    pub detail: Value,
    pub at: Option<DateTime<Utc>>,
}

pub fn observation(said: Said<'_>) -> Observation {
    let at = said.at.unwrap_or_else(Utc::now);
    let (state, value) = match said.known {
        Known::Is(value) => (Seen::Settled, value),
        Known::IsNot(value) => (Seen::Excluded, value),
    };
    Observation {
        point: said.point.to_owned(),
        axis: said.axis.to_owned(),
        item_key: said.item_key,
        state,
        value: Some(value.to_owned()),
        writer: said.writer,
        source: said.source,
        source_version: VERSION,
        source_key: said.source_key,
        assisted: false,
        partial: false,
        observed_at: at,
        available_at: at,
        detail: said.detail,
        withdrawn: false,
    }
}

async fn keep(persist: &PersistHandle, what: &str, seen: Vec<Observation>) {
    if let Err(error) = observe(persist, &seen).await {
        tracing::warn!(%error, what, "lesson evidence: a review could not be kept");
    }
}

async fn found(persist: &PersistHandle, ids: &[i64], what: &str) -> Vec<LessonSubject> {
    subjects(persist, ids).await.unwrap_or_else(|error| {
        tracing::warn!(%error, what, "lesson evidence: the reviewed lesson could not be read");
        Vec::new()
    })
}

pub fn of_placement(
    lesson: &LessonSubject,
    decision: PlacementDecision,
    reason: Option<&str>,
) -> Vec<Observation> {
    let Some(home) = lesson.placement.as_deref() else {
        return Vec::new();
    };
    let known = match (decision, reason) {
        (PlacementDecision::Accepted, _) => Known::Is(home),
        (PlacementDecision::Declined, None | Some("wrong_home")) => Known::IsNot(home),
        _ => return Vec::new(),
    };
    [Some(lesson.key()), lesson.proposal.clone()]
        .into_iter()
        .flatten()
        .map(|item_key| {
            observation(Said {
                point: relate_pick::POINT,
                axis: placement_pick::HOME_KEY,
                item_key,
                known,
                writer: OPERATOR,
                source: OPERATOR_PLACEMENT,
                source_key: format!("placement_review:{}", lesson.id),
                detail: json!({ "lesson_id": lesson.id, "reason": reason }),
                at: None,
            })
        })
        .collect()
}

pub async fn placement(
    persist: &PersistHandle,
    lesson_id: i64,
    decision: PlacementDecision,
    reason: Option<&str>,
) {
    let what = "placement";
    for lesson in found(persist, &[lesson_id], what).await {
        keep(persist, what, of_placement(&lesson, decision, reason)).await;
    }
}

pub fn of_author(
    lesson: &LessonSubject,
    topic: Option<&str>,
    supersedes: Option<i64>,
) -> Vec<Observation> {
    let source_key = format!("lesson:{}", lesson.id);
    let filed = topic.map(|topic| {
        observation(Said {
            point: topic_pick::POINT,
            axis: LESSON_AXIS,
            item_key: lesson.key(),
            known: Known::Is(topic),
            writer: SESSION,
            source: AUTHORED_TOPIC,
            source_key: source_key.clone(),
            detail: json!({ "lesson_id": lesson.id }),
            at: Some(lesson.created_at),
        })
    });
    let replaced = supersedes.map(|older| {
        observation(Said {
            point: relation::POINT,
            axis: relation::RELATION_KEY,
            item_key: keys::pair(lesson.id, older),
            known: Known::Is(KIND_SUPERSEDES),
            writer: SESSION,
            source: DECLARED_REPLACEMENT,
            source_key: source_key.clone(),
            detail: json!({ "newer": lesson.id, "older": older }),
            at: Some(lesson.created_at),
        })
    });
    filed.into_iter().chain(replaced).collect()
}

pub async fn audience_stated(persist: &PersistHandle, lesson_id: i64, audience: &str) {
    let what = "stated audience";
    for lesson in found(persist, &[lesson_id], what).await {
        let said = observation(Said {
            point: audience_pass::POINT,
            axis: AUDIENCE_AXIS,
            item_key: lesson.key(),
            known: Known::Is(audience),
            writer: SESSION,
            source: AUTHORED_AUDIENCE,
            source_key: format!("lesson:{}", lesson.id),
            detail: json!({ "lesson_id": lesson.id }),
            at: Some(lesson.created_at),
        });
        keep(persist, what, vec![said]).await;
    }
}

pub async fn authored(
    persist: &PersistHandle,
    lesson_id: i64,
    topic: Option<&str>,
    supersedes: Option<i64>,
) {
    if topic.is_none() && supersedes.is_none() {
        return;
    }
    let what = "authored lesson";
    for lesson in found(persist, &[lesson_id], what).await {
        keep(persist, what, of_author(&lesson, topic, supersedes)).await;
    }
}

pub fn of_relation(
    row: &LessonRelationRow,
    confirmed: bool,
    right: Option<&str>,
) -> Vec<Observation> {
    let newer_is_from = (row.from_lesson_created_at, row.from_lesson_id)
        >= (row.to_lesson_created_at, row.to_lesson_id);
    let (newer, older) = if newer_is_from {
        (row.from_lesson_id, row.to_lesson_id)
    } else {
        (row.to_lesson_id, row.from_lesson_id)
    };
    let known = match (confirmed, right) {
        (true, _) => Known::Is(&row.kind),
        (false, Some(right)) => Known::Is(right),
        (false, None) => Known::IsNot(&row.kind),
    };
    let detail = json!({
        "relation_id": row.id, "stored_as": row.kind, "newer": newer, "older": older,
        "decision_attempt_id": row.evidence_json.get("decision_attempt_id"),
    });
    let said = |axis: &'static str, known: Known<'_>| {
        observation(Said {
            point: relation::POINT,
            axis,
            item_key: keys::pair(newer, older),
            known,
            writer: OPERATOR,
            source: OPERATOR_RELATION,
            source_key: format!("relation:{}", row.id),
            detail: detail.clone(),
            at: None,
        })
    };
    let mut seen = vec![said(relation::RELATION_KEY, known)];
    if row.method == crate::lesson_relations::METHOD_ARTIFACT_REFERENCE && confirmed {
        seen.push(said(relation::CITES_KEY, Known::Is("true")));
    }
    seen
}

pub async fn related(
    persist: &PersistHandle,
    row: &LessonRelationRow,
    confirmed: bool,
    right: Option<&str>,
) {
    keep(persist, "relation", of_relation(row, confirmed, right)).await;
}

pub fn of_topics(row: &TopicMergeRow, together: bool) -> Observation {
    observation(Said {
        point: purpose_pick::POINT,
        axis: CANDIDATE_AXIS,
        item_key: keys::topics(row.project_id, &row.from_topic, &row.to_topic),
        known: Known::Is(if together { "true" } else { "false" }),
        writer: OPERATOR,
        source: OPERATOR_TOPICS,
        source_key: format!("topic_merge:{}", row.id),
        detail: json!({
            "topic_merge_id": row.id, "survivor": row.to_topic, "was": row.status,
            "found_by": row.found_by, "batch": row.batch,
        }),
        at: None,
    })
}

pub async fn topics(persist: &PersistHandle, before: &TopicMergeRow, together: bool) {
    keep(persist, "topic merge", vec![of_topics(before, together)]).await;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LessonReview<'a> {
    KeptAsWritten,
    OnlyAStatus,
    Restored { archived: &'a str },
}

pub fn of_review(lesson: &LessonSubject, review: LessonReview<'_>) -> Vec<Observation> {
    let shape = |rule: &str, source_key: String| {
        observation(Said {
            point: shape_gate::POINT,
            axis: LESSON_AXIS,
            item_key: lesson.key(),
            known: Known::Is(rule),
            writer: OPERATOR,
            source: OPERATOR_LESSON_REVIEW,
            source_key,
            detail: json!({ "lesson_id": lesson.id }),
            at: None,
        })
    };
    let reviewed = format!("lesson_review:{}", lesson.id);
    match review {
        LessonReview::KeptAsWritten => vec![shape("true", reviewed)],
        LessonReview::OnlyAStatus => vec![shape("false", reviewed)],
        LessonReview::Restored {
            archived: "not_a_lesson",
        } => vec![shape("true", format!("lesson_restored:{}", lesson.id))],
        LessonReview::Restored { archived } => restored_from(lesson, archived),
    }
}

fn restored_from(lesson: &LessonSubject, archived: &str) -> Vec<Observation> {
    let Some(proposal) = lesson.proposal.as_deref() else {
        return Vec::new();
    };
    let (axis, item_key, wrong) = match (archived, lesson.duplicate_of) {
        ("duplicate", Some(twin)) => (RELATION_AXIS, keys::neighbour(proposal, twin), "skip"),
        ("covered", _) => (placement_pick::HOME_KEY, proposal.to_owned(), "nowhere"),
        _ => return Vec::new(),
    };
    vec![observation(Said {
        point: relate_pick::POINT,
        axis,
        item_key,
        known: Known::IsNot(wrong),
        writer: OPERATOR,
        source: OPERATOR_RESTORED,
        source_key: format!("lesson_restored:{}", lesson.id),
        detail: json!({ "lesson_id": lesson.id, "archived_as": archived }),
        at: None,
    })]
}

pub async fn reviewed(persist: &PersistHandle, lesson_id: i64, review: LessonReview<'_>) {
    let what = "lesson review";
    for lesson in found(persist, &[lesson_id], what).await {
        keep(persist, what, of_review(&lesson, review)).await;
    }
}

pub async fn restored(persist: &PersistHandle, before: &LessonSubject) {
    if let Some(archived) = before.archived.as_deref() {
        let seen = of_review(before, LessonReview::Restored { archived });
        keep(persist, "restored lesson", seen).await;
    }
}

pub fn of_filing(
    before: &LessonSubject,
    topic: Option<&str>,
    audience: Option<&str>,
) -> Vec<Observation> {
    let said = |point: &'static str, axis: &'static str, source: &'static str, value: &str, was| {
        observation(Said {
            point,
            axis,
            item_key: before.key(),
            known: Known::Is(value),
            writer: OPERATOR,
            source,
            source_key: format!("filing:{}", before.id),
            detail: json!({ "lesson_id": before.id, "was": was }),
            at: None,
        })
    };
    let topic = topic.map(|topic| {
        said(
            topic_pick::POINT,
            LESSON_AXIS,
            OPERATOR_TOPIC,
            topic,
            before.topic.as_deref(),
        )
    });
    let audience = audience.map(|audience| {
        said(
            audience_pass::POINT,
            AUDIENCE_AXIS,
            OPERATOR_AUDIENCE,
            audience,
            before.audience.as_deref(),
        )
    });
    topic.into_iter().chain(audience).collect()
}

pub async fn filed(
    persist: &PersistHandle,
    before: &LessonSubject,
    topic: Option<&str>,
    audience: Option<&str>,
) {
    keep(persist, "filing", of_filing(before, topic, audience)).await;
}

pub fn of_retry(project: i64, typed: &str, meant: &str, session: &str) -> Observation {
    observation(Said {
        point: recall::POINT,
        axis: TYPED_AXIS,
        item_key: keys::recall(project, typed),
        known: Known::Is(meant),
        writer: SESSION,
        source: RECALL_RETRY,
        source_key: format!("recall:{session}/{typed}"),
        detail: json!({ "typed": typed, "project_id": project }),
        at: None,
    })
}

pub async fn retried(
    persist: &PersistHandle,
    project: i64,
    typed: &str,
    meant: &str,
    session: &str,
) -> Result<i64, PersistError> {
    observe(persist, &[of_retry(project, typed, meant, session)]).await
}

#[cfg(test)]
#[path = "reviews_tests.rs"]
mod tests;
