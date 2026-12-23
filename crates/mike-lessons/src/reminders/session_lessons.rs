use std::collections::HashMap;

use crate::extract::request::TurnOrigin;
use crate::lesson_cache::{Ask, MatchOn, SessionAudience};
use crate::lesson_delivery::candidates::{CandidateAsk, ClientHeld, candidates};
use crate::lesson_delivery::supply_tally::{Outcome, SupplyTally};
use crate::lesson_worker::{InjectableLesson, LessonSnapshot};
use crate::llm::decisions::point::Decider;
use crate::proxy::remote_control::inject::PushDeps;
use crate::store::models::{ReminderSource, RequestId};

use super::session_lessons_query::{Captured, ConversationAsk, Steps, conversation_ask};
use super::supply_floor::decided::Moment;
use super::{RemindersConfig, RemindersOutcome, formatter, push_or_append_reminder, supply_floor};

const APPROVED_BYTES: usize = 6000;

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

pub async fn apply_session_lessons(req: SessionLessonsRequest<'_>) -> RemindersOutcome {
    apply_session_lessons_with_floor(req, &Captured::default(), None).await
}

pub async fn apply_session_lessons_with_floor(
    req: SessionLessonsRequest<'_>,
    captured: &Captured,
    floor: Option<&Decider>,
) -> RemindersOutcome {
    let ask = conversation_ask(req.body_bytes, captured, Steps::Newest);
    apply_session_lessons_counted(req, &ask, floor)
        .await
        .outcome
}

struct Candidates<'a> {
    approved: Vec<&'a InjectableLesson>,
    open: Vec<&'a InjectableLesson>,
    held_at: HashMap<i64, f32>,
    tally: SupplyTally,
}

impl<'a> Candidates<'a> {
    fn of(req: &SessionLessonsRequest<'a>, turn: Option<RequestId>, judged: bool) -> Self {
        let held_for_good = judged && !req.is_tool_loop;
        let (all, tally) =
            proxy_candidates(req.snapshot, req.session_id, req.project_id, held_for_good);
        let approved = if judged {
            approved_in_turn(req, turn, &all)
        } else {
            Vec::new()
        };
        let held_at = if judged && req.is_tool_loop {
            supply_floor::held_at(req.session_id, &all)
        } else {
            HashMap::new()
        };
        let open = all
            .into_iter()
            .filter(|lesson| !approved.iter().any(|known| known.id == lesson.id))
            .collect();
        Self {
            approved,
            open,
            held_at,
            tally,
        }
    }
}

fn approved_in_turn<'a>(
    req: &SessionLessonsRequest<'a>,
    turn: Option<RequestId>,
    lessons: &[&'a InjectableLesson],
) -> Vec<&'a InjectableLesson> {
    let mut bytes = APPROVED_BYTES;
    supply_floor::approved_in_turn(req.session_id, turn, lessons)
        .into_iter()
        .filter(|lesson| req.audience.admits(lesson))
        .filter(|lesson| !req.recall_injector_enabled || !req.snapshot.withholds_content(lesson))
        .take(req.cfg.max_lessons_to_inject)
        .take_while(|lesson| {
            let left = bytes.checked_sub(lesson.text.len());
            bytes = left.unwrap_or_default();
            left.is_some()
        })
        .collect()
}

pub fn has_candidates(
    snapshot: &LessonSnapshot,
    session_id: &str,
    project_id: Option<i64>,
) -> bool {
    !proxy_candidates(snapshot, session_id, project_id, false)
        .0
        .is_empty()
}

fn proxy_candidates<'a>(
    snapshot: &'a LessonSnapshot,
    session_id: &'a str,
    project_id: Option<i64>,
    jev_earlier: bool,
) -> (Vec<&'a InjectableLesson>, SupplyTally) {
    candidates(&CandidateAsk {
        snapshot,
        session_id,
        project_id,
        client: ClientHeld::default(),
        content_only: false,
        jev_earlier,
    })
}

pub async fn apply_session_lessons_counted(
    req: SessionLessonsRequest<'_>,
    ask: &ConversationAsk,
    floor: Option<&Decider>,
) -> CountedLessons {
    let own_lane = matches!(
        req.turn_origin,
        TurnOrigin::Primary | TurnOrigin::PrimaryFirst
    );
    if !req.cfg.inject_lessons || req.project_id.is_none() || !own_lane {
        return CountedLessons::skipped();
    }
    let relevance = &req.snapshot.relevance;
    relevance.want_state(req.session_id, &ask.query, &ask.newest_prompt);
    if req.is_tool_loop
        && !relevance.query_ready(req.session_id, &ask.query)
        && !relevance.is_embedded(&ask.step)
    {
        return CountedLessons::skipped();
    }
    let Candidates {
        approved,
        open,
        held_at,
        mut tally,
    } = Candidates::of(&req, ask.turn, floor.is_some());
    let SessionLessonsRequest {
        body_bytes,
        session_id,
        is_tool_loop,
        snapshot,
        cfg,
        recall_injector_enabled,
        request_id,
        push_deps,
        audience,
        ..
    } = req;
    let selection = relevance.select_counted(
        &open,
        Ask {
            session: session_id,
            query: &ask.query,
            match_on: if is_tool_loop {
                MatchOn::QueryOrStep {
                    step: &ask.step,
                    held_at: &held_at,
                    words_alone: false,
                }
            } else {
                MatchOn::Query
            },
            limit: cfg.max_lessons_to_inject - approved.len(),
            audience,
        },
    );
    tally.ranked(&selection);
    let moment = Moment::of(session_id, ask.turn, &selection.chosen);
    let picked: Vec<_> = approved.into_iter().chain(selection.chosen).collect();
    let asked = picked.len();
    let all_lessons = match floor {
        Some(decider) => {
            let text = supply_floor::task_and_step(&ask.query, &ask.step);
            let context =
                supply_floor::Context::for_request(session_id, request_id, &text).at(moment);
            supply_floor::keep_above_floor(decider, &context, picked).await
        }
        None => picked,
    };
    tally.jev_kept(asked, all_lessons.len());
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
            supply: Some(Outcome { tally, early: None }),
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
        supply: Some(Outcome { tally, early: None }),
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
        .filter_map(|lesson| lesson.topic.clone())
        .filter(|topic| !holdings.holds_topic(session_id, topic))
        .filter(|topic| seen.insert(topic.clone()))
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
