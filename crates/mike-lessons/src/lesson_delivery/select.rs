use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::candidates::{CandidateAsk, ClientHeld, LeaveOut, candidates};
use super::held::{HeldTag, held_lesson_tags, is_held};
use super::supply_tally::SupplyTally;
use crate::lesson_cache::supply_hold::{self, Standing};
use crate::lesson_cache::{Ask, SessionAudience};
use crate::lesson_worker::{InjectableLesson, LessonSnapshot};
use crate::recall_injector::topic_line;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DeliveredLesson {
    pub id: i64,
    pub kind: String,
    pub text: String,
    pub revision: String,
    pub rev: i32,
    #[serde(skip)]
    pub situational: bool,
}

pub struct PromptLessons<'a> {
    pub snapshot: &'a LessonSnapshot,
    pub session_id: &'a str,
    pub project_id: Option<i64>,
    pub prompt: &'a str,
    pub held: &'a [i64],
    pub held_versions: Option<&'a HashMap<i64, String>>,
    pub held_tags: &'a [HeldTag],
    pub limit: usize,
    pub content_only: bool,
    pub audience: SessionAudience,
}

pub(super) fn project_pool(
    snapshot: &LessonSnapshot,
    project_id: Option<i64>,
) -> impl Iterator<Item = &InjectableLesson> {
    snapshot
        .shared
        .iter()
        .chain(snapshot.for_project(project_id).iter())
}

pub fn already_present_ids(
    snapshot: &LessonSnapshot,
    session_id: &str,
    project_id: Option<i64>,
) -> Vec<i64> {
    let supplies = supply_hold::supplies(session_id);
    let mut ids = Vec::new();
    for lesson in project_pool(snapshot, project_id) {
        let present = !lesson.route.is_injection()
            || snapshot.relevance.standing(&supplies, lesson) == Standing::Held;
        if present && !ids.contains(&lesson.id) {
            ids.push(lesson.id);
        }
    }
    ids
}

pub fn revisions_of(
    snapshot: &LessonSnapshot,
    project_id: Option<i64>,
    ids: &[i64],
) -> Vec<(i64, i32)> {
    let mut held = Vec::new();
    for lesson in project_pool(snapshot, project_id) {
        if ids.contains(&lesson.id) && !held.iter().any(|(id, _)| *id == lesson.id) {
            held.push((lesson.id, lesson.revision));
        }
    }
    held
}

pub fn client_held(
    snapshot: &LessonSnapshot,
    project_id: Option<i64>,
    held_versions: &HashMap<i64, String>,
) -> Vec<(i64, i32)> {
    let mut held = Vec::new();
    for lesson in project_pool(snapshot, project_id) {
        let current = held_versions.get(&lesson.id) == Some(&revision(lesson));
        if current && !held.iter().any(|(id, _)| *id == lesson.id) {
            held.push((lesson.id, lesson.revision));
        }
    }
    held
}

pub fn tagged_in_body(
    snapshot: &LessonSnapshot,
    project_id: Option<i64>,
    body: &[u8],
) -> Vec<(i64, i32)> {
    let tags = held_lesson_tags(body);
    if tags.is_empty() {
        return Vec::new();
    }
    let mut held = Vec::new();
    for lesson in project_pool(snapshot, project_id) {
        if is_held(&tags, lesson) && !held.iter().any(|(id, _)| *id == lesson.id) {
            held.push((lesson.id, lesson.revision));
        }
    }
    held
}

pub struct PromptSelection {
    pub lessons: Vec<DeliveredLesson>,
    pub tally: SupplyTally,
}

pub fn select_counted(request: PromptLessons<'_>) -> PromptSelection {
    let ask = CandidateAsk {
        snapshot: request.snapshot,
        session_id: request.session_id,
        project_id: request.project_id,
        client: ClientHeld {
            ids: request.held,
            versions: request.held_versions,
            tags: request.held_tags,
        },
        leave_out: if request.content_only {
            LeaveOut::Withheld
        } else {
            LeaveOut::Nothing
        },
        jev_earlier: true,
    };
    let (candidates, mut tally) = candidates(&ask);
    let selection = request.snapshot.relevance.select_counted(
        &candidates,
        Ask {
            session: request.session_id,
            query: request.prompt,
            limit: request.limit,
            audience: request.audience,
            topic_only: None,
        },
    );
    tally.ranked(&selection);
    let lessons: Vec<DeliveredLesson> = selection
        .chosen
        .into_iter()
        .map(|lesson| DeliveredLesson {
            id: lesson.id,
            kind: lesson.kind.clone(),
            text: lesson.text.trim().to_owned(),
            revision: revision(lesson),
            rev: lesson.revision,
            situational: lesson.situational,
        })
        .collect();
    tally.supplied = i32::try_from(lessons.len()).unwrap_or(i32::MAX);
    PromptSelection { lessons, tally }
}

pub(super) fn revision(lesson: &InjectableLesson) -> String {
    hex::encode(Sha256::digest(
        format!("{}:{}:{:?}", lesson.kind, lesson.text, lesson.topic).as_bytes(),
    ))
}

pub fn known_topics(snapshot: &LessonSnapshot, project_id: Option<i64>) -> BTreeSet<String> {
    project_pool(snapshot, project_id)
        .filter(|lesson| snapshot.withholds_content(lesson))
        .filter_map(|lesson| lesson.topic.clone())
        .collect()
}

pub fn catalog_for_prompt(
    snapshot: &LessonSnapshot,
    session: &str,
    project_id: Option<i64>,
    prompt: &str,
    audience: SessionAudience,
) -> Vec<String> {
    let holdings = snapshot.relevance.holdings();
    let candidates: Vec<_> = project_pool(snapshot, project_id)
        .filter(|lesson| snapshot.withholds_content(lesson))
        .filter(|lesson| !lesson.recorded_by(session))
        .filter(|lesson| {
            lesson
                .topic
                .as_deref()
                .is_none_or(|topic| !holdings.holds_topic(session, topic))
        })
        .collect();
    let selected = snapshot.relevance.select(
        &candidates,
        Ask {
            session,
            query: prompt,
            limit: 3,
            audience,
            topic_only: Some(&snapshot.topic_withheld),
        },
    );
    let mut best = BTreeMap::new();
    for lesson in selected {
        if let Some(topic) = lesson.topic.as_deref() {
            best.entry(topic)
                .or_insert_with(|| topic_line::entry(topic, lesson));
        }
    }
    best.into_values().collect()
}
