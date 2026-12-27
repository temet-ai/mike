use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};

use super::audience::of_a_program;
use super::candidates::{CandidateAsk, ClientHeld, LeaveOut, candidates, newer_present};
use super::early_draw;
use super::held::{HeldTag, held_lesson_tags, is_held};
use super::supply_tally::SupplyTally;
use super::worked_example::{Now, is_worked_example};
use crate::lesson_cache::supply_hold::{self, Standing};
use crate::lesson_cache::{Ask, SessionAudience};
use crate::lesson_worker::{InjectableLesson, LessonSnapshot};
use crate::recall_injector::topic_line;
use crate::reminders::supply_floor::topic_is_held;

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

impl DeliveredLesson {
    pub fn of(lesson: &InjectableLesson) -> Self {
        Self {
            id: lesson.id,
            kind: lesson.kind.clone(),
            text: lesson.text.trim().to_owned(),
            revision: revision(lesson),
            rev: lesson.revision,
            situational: lesson.situational,
        }
    }
}

pub struct PromptLessons<'a> {
    pub snapshot: &'a LessonSnapshot,
    pub session_id: &'a str,
    pub project_id: Option<i64>,
    pub prompt: &'a str,
    pub now: Now<'a>,
    pub held: &'a [i64],
    pub held_versions: Option<&'a HashMap<i64, String>>,
    pub placed_versions: Option<&'a HashMap<i64, String>>,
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
        placed_versions: request.placed_versions,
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
        query: request.prompt,
        now: request.now,
    };
    let mut offers = candidates(&ask);
    let selection = offers.choose(
        request.snapshot,
        Ask {
            session: request.session_id,
            query: request.prompt,
            limit: request.limit,
            program: of_a_program(request.session_id, &request.audience),
            audience: request.audience,
            topic_only: None,
        },
    );
    let mut tally = offers.tally;
    let room = request.limit.saturating_sub(selection.chosen.len());
    let draws = early_draw::enrol(
        (request.session_id, room),
        request.snapshot.relevance.shares(),
        &selection.considered,
    );
    tally.enrolled(&draws);
    let drawn = draws
        .iter()
        .filter(|one| one.draw.drawn)
        .map(|one| one.lesson);
    let lessons: Vec<DeliveredLesson> = selection
        .chosen
        .into_iter()
        .chain(drawn)
        .map(DeliveredLesson::of)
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

pub const MOST_TOPICS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TopicLine {
    pub topic: String,
    pub entry: String,
    pub lesson_id: i64,
    pub kind: String,
    pub text: String,
    pub situational: bool,
}

impl TopicLine {
    fn of(topic: &str, lesson: &InjectableLesson) -> Self {
        Self {
            topic: topic.to_owned(),
            entry: topic_line::entry(topic, lesson),
            lesson_id: lesson.id,
            kind: lesson.kind.clone(),
            text: lesson.text.clone(),
            situational: lesson.situational,
        }
    }
}

pub struct PromptTopics<'a> {
    pub snapshot: &'a LessonSnapshot,
    pub session: &'a str,
    pub project_id: Option<i64>,
    pub prompt: &'a str,
    pub limit: usize,
    pub audience: SessionAudience,
}

pub fn topics_for_prompt(request: PromptTopics<'_>) -> Vec<TopicLine> {
    let PromptTopics {
        snapshot,
        session,
        project_id,
        prompt,
        limit,
        audience,
    } = request;
    let holdings = snapshot.relevance.holdings();
    let supplies = supply_hold::supplies(session);
    let present = newer_present(snapshot, (session, project_id), |lesson| {
        snapshot.relevance.standing(&supplies, lesson) == Standing::Held
    });
    let candidates: Vec<_> = project_pool(snapshot, project_id)
        .filter(|lesson| snapshot.withholds_content(lesson))
        .filter(|lesson| !is_worked_example(lesson.topic.as_deref()))
        .filter(|lesson| !lesson.recorded_by(session))
        .filter(|lesson| !topic_is_held(session, lesson.id))
        .filter(|lesson| !snapshot.repeats_one_of(lesson.id, &present))
        .filter(|lesson| {
            lesson.topic.as_deref().is_none_or(|topic| {
                audience.admits_topic(topic) && !holdings.holds_topic(session, topic)
            })
        })
        .collect();
    let selected = snapshot.relevance.select_distinct(
        &candidates,
        Ask {
            session,
            query: prompt,
            limit,
            program: of_a_program(session, &audience),
            audience,
            topic_only: Some(&snapshot.topic_withheld),
        },
        &snapshot.repeats,
    );
    let mut named = HashSet::new();
    selected
        .chosen
        .into_iter()
        .filter_map(|lesson| Some((lesson.topic.as_deref()?, lesson)))
        .filter(|(topic, _)| named.insert(*topic))
        .map(|(topic, lesson)| TopicLine::of(topic, lesson))
        .collect()
}
