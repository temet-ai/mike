use std::collections::HashSet;

use crate::extract::request::TurnOrigin;
use crate::lesson_cache::{Ask, SessionAudience};
use crate::lesson_delivery::candidates::{CandidateAsk, ClientHeld, LeaveOut, Offers, candidates};
use crate::lesson_delivery::supply_tally::Outcome;
use crate::lesson_delivery::worked_example::Now;
use crate::lesson_worker::{InjectableLesson, LessonSnapshot};
use crate::proxy::remote_control::inject::PushDeps;
use crate::recall_injector::topic_line;
use crate::store::models::{ReminderSource, RequestId};

use super::supply_floor::rows::keep_for_prompt;
use super::supply_floor::{Candidate, Context};
use super::{RemindersConfig, RemindersOutcome, formatter, push_or_append_reminder};

pub struct SessionLessonsRequest<'a> {
    pub body_bytes: &'a [u8],
    pub session_id: &'a str,
    pub project_id: Option<i64>,
    pub is_tool_loop: bool,
    pub turn_origin: &'a TurnOrigin,
    pub snapshot: &'a LessonSnapshot,
    pub cfg: &'a RemindersConfig,
    pub recall_injector_enabled: bool,
    pub request_id: RequestId,
    pub push_deps: &'a PushDeps,
    pub audience: SessionAudience,
}

pub struct CountedLessons {
    pub outcome: RemindersOutcome,
    pub supply: Option<Outcome>,
}

impl CountedLessons {
    fn skipped() -> Self {
        Self {
            outcome: RemindersOutcome::Unchanged,
            supply: None,
        }
    }
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn apply_session_lessons(req: SessionLessonsRequest<'_>) -> RemindersOutcome {
    apply_session_lessons_with_floor(req, &[], None).await
}

#[cfg(any(test, feature = "test-seams"))]
pub async fn apply_session_lessons_with_floor(
    req: SessionLessonsRequest<'_>,
    captured_prompts: &[String],
    floor: Option<&crate::llm::decisions::point::Decider>,
) -> RemindersOutcome {
    apply_session_lessons_counted(req, captured_prompts, floor)
        .await
        .outcome
}

fn proxy_candidates<'a>(
    snapshot: &'a LessonSnapshot,
    session_id: &'a str,
    project_id: Option<i64>,
    recall_injector_enabled: bool,
    (jev_earlier, query): (bool, &'a str),
    now: Now<'a>,
) -> Offers<'a> {
    candidates(&CandidateAsk {
        snapshot,
        session_id,
        project_id,
        client: ClientHeld::default(),
        placed_versions: None,
        leave_out: if recall_injector_enabled {
            LeaveOut::CoveredShared
        } else {
            LeaveOut::Nothing
        },
        jev_earlier,
        query,
        now,
    })
}

fn without_newer_beside<'a>(
    snapshot: &LessonSnapshot,
    mut kept: Vec<&'a InjectableLesson>,
) -> Vec<&'a InjectableLesson> {
    let sent: HashSet<i64> = kept.iter().map(|lesson| lesson.id).collect();
    kept.retain(|lesson| !snapshot.repeats_one_of(lesson.id, &sent));
    kept
}

async fn for_model<'a>(
    snapshot: &LessonSnapshot,
    (session_id, project_id, prompt): (&str, Option<i64>, &str),
    floor: Option<&crate::llm::decisions::point::Decider>,
    tally: &mut crate::lesson_delivery::supply_tally::SupplyTally,
    kept: Vec<&'a InjectableLesson>,
) -> Vec<&'a InjectableLesson> {
    let sent = kept.len();
    let mut all_lessons = without_newer_beside(snapshot, kept);
    tally.held_since(sent - all_lessons.len());
    crate::model_need::filter(
        snapshot,
        (session_id, project_id, prompt),
        floor,
        tally,
        &mut all_lessons,
        |lesson| Some(crate::lesson_delivery::DeliveredLesson::of(lesson)),
    )
    .await;
    all_lessons
}

pub async fn apply_session_lessons_counted(
    req: SessionLessonsRequest<'_>,
    captured_prompts: &[String],
    floor: Option<&crate::llm::decisions::point::Decider>,
) -> CountedLessons {
    let SessionLessonsRequest {
        body_bytes,
        session_id,
        project_id,
        is_tool_loop,
        turn_origin,
        snapshot,
        cfg,
        recall_injector_enabled,
        request_id,
        push_deps,
        audience,
    } = req;

    if !cfg.inject_lessons || project_id.is_none() {
        return CountedLessons::skipped();
    }

    let ask = super::session_lessons_query::conversation_ask(body_bytes, captured_prompts);
    let query = ask.query.as_str();
    if !matches!(turn_origin, TurnOrigin::Primary | TurnOrigin::PrimaryFirst) {
        return CountedLessons::skipped();
    }
    snapshot
        .relevance
        .want_state(session_id, query, &ask.newest_prompt);
    if is_tool_loop && !snapshot.relevance.query_ready(session_id, query) {
        return CountedLessons::skipped();
    }
    let mut offers = proxy_candidates(
        snapshot,
        session_id,
        project_id,
        recall_injector_enabled,
        (floor.is_some(), query),
        ask.now(),
    );
    let selection = offers.choose(
        snapshot,
        Ask {
            session: session_id,
            query,
            limit: cfg.max_lessons_to_inject,
            program: crate::lesson_delivery::audience::of_a_program(session_id, &audience),
            audience,
            topic_only: recall_injector_enabled.then(|| snapshot.topic_withheld.as_ref()),
        },
    );
    let mut tally = offers.tally;
    let selected = selection.chosen;
    let asked = selected.len();
    let context = Context::for_request(session_id, &ask.asked);
    let kept = keep_for_prompt(floor, context, selected, |lesson| Candidate::from(*lesson)).await;
    tally.jev_kept(asked, &kept);
    let all_lessons = for_model(
        snapshot,
        (session_id, project_id, &ask.newest_prompt),
        floor,
        &mut tally,
        kept.rows,
    )
    .await;
    let reminder_text = build_session_lesson_reminder_text(
        session_id,
        &all_lessons,
        snapshot,
        recall_injector_enabled,
    );
    let Some(reminder_text) = reminder_text.filter(|_| !all_lessons.is_empty()) else {
        tally.supplied = 0;
        return CountedLessons {
            outcome: RemindersOutcome::Unchanged,
            supply: Some(Outcome {
                tally,
                ..Outcome::default()
            }),
        };
    };
    let injected_lesson_ids =
        content_injected_lesson_ids(&all_lessons, snapshot, recall_injector_enabled);
    let outcome = push_or_append_reminder(super::PushOrAppendRequest {
        push_deps,
        session_id,
        body_bytes,
        source: ReminderSource::Lesson,
        reminder_text,
        source_finding_ids: injected_lesson_ids,
        source_request_id: 0,
        request_id,
    })
    .await;
    CountedLessons {
        outcome,
        supply: Some(Outcome {
            tally,
            ..Outcome::default()
        }),
    }
}

fn catalog_topics(
    session_id: &str,
    all_lessons: &[&InjectableLesson],
    snapshot: &LessonSnapshot,
) -> Vec<String> {
    let holdings = snapshot.relevance.holdings();
    let mut seen = std::collections::HashSet::new();
    all_lessons
        .iter()
        .filter(|lesson| snapshot.withholds_content(lesson))
        .filter_map(|lesson| lesson.topic.as_deref().map(|topic| (topic, lesson)))
        .filter(|(topic, _)| !holdings.holds_topic(session_id, topic))
        .filter(|(topic, _)| seen.insert(*topic))
        .map(|(topic, lesson)| topic_line::entry(topic, lesson))
        .collect()
}

pub fn build_session_lesson_reminder_text(
    session_id: &str,
    all_lessons: &[&InjectableLesson],
    snapshot: &LessonSnapshot,
    recall_injector_enabled: bool,
) -> Option<String> {
    if !recall_injector_enabled {
        let injectable: Vec<(String, String)> = all_lessons
            .iter()
            .map(|l| (l.kind.clone(), l.text.clone()))
            .collect();
        return formatter::build_lessons_reminder_text(&injectable);
    }

    let unique_topics = catalog_topics(session_id, all_lessons, snapshot);
    let content_lessons: Vec<(String, String)> = all_lessons
        .iter()
        .filter(|l| !snapshot.withholds_content(l))
        .map(|l| (l.kind.clone(), l.text.clone()))
        .collect();

    match (unique_topics.is_empty(), content_lessons.is_empty()) {
        (false, true) => {
            crate::recall_injector::formatter::memory_note_for(session_id, &unique_topics)
        }
        (true, false) => formatter::build_lessons_reminder_text(&content_lessons),
        (false, false) => {
            let mut parts = Vec::new();
            if let Some(content_block) = formatter::build_lessons_reminder_text(&content_lessons) {
                parts.push(content_block);
            }
            if let Some(catalog) =
                crate::recall_injector::formatter::memory_note_for(session_id, &unique_topics)
            {
                parts.push(catalog);
            }
            if parts.is_empty() {
                None
            } else {
                Some(parts.join("\n"))
            }
        }
        (true, true) => None,
    }
}

pub fn content_injected_lesson_ids(
    all_lessons: &[&InjectableLesson],
    snapshot: &LessonSnapshot,
    recall_injector_enabled: bool,
) -> Vec<i64> {
    all_lessons
        .iter()
        .filter(|l| !recall_injector_enabled || !snapshot.withholds_content(l))
        .map(|l| l.id)
        .collect()
}
