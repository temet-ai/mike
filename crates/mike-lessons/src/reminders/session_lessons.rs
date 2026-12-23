use crate::extract::request::TurnOrigin;
use crate::lesson_cache::{Ask, LessonRelevance, SessionAudience};
use crate::lesson_delivery::candidates::{CandidateAsk, ClientHeld, candidates};
use crate::lesson_delivery::supply_tally::{Outcome, SupplyTally};
use crate::lesson_worker::{InjectableLesson, LessonSnapshot};
use crate::llm::decisions::point::Decider;
use crate::proxy::remote_control::inject::PushDeps;
use crate::store::models::{ReminderSource, RequestId};

use super::session_lessons_query::{Captured, ConversationAsk, Steps, conversation_ask};
use super::{RemindersConfig, RemindersOutcome, formatter, push_or_append_reminder, supply_floor};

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

struct Cues<'q> {
    query: &'q str,
    step: &'q str,
}

impl<'q> Cues<'q> {
    fn ready(
        relevance: &LessonRelevance,
        session_id: &str,
        ask: &'q ConversationAsk,
        is_tool_loop: bool,
    ) -> Option<Self> {
        if !is_tool_loop {
            return Some(Self {
                query: &ask.query,
                step: "",
            });
        }
        let ready = |is_ready: bool, text: &'q str| if is_ready { text } else { "" };
        let cues = Self {
            query: ready(relevance.query_ready(session_id, &ask.query), &ask.query),
            step: ready(relevance.is_embedded(&ask.step), &ask.step),
        };
        (!cues.query.is_empty() || !cues.step.is_empty()).then_some(cues)
    }

    fn told_to_jev(&self) -> String {
        if self.step.is_empty() {
            return self.query.to_owned();
        }
        format!(
            "{}\n\nThe assistant is now doing this:\n{}",
            self.query, self.step
        )
    }
}

struct Picked<'a> {
    approved: Vec<&'a InjectableLesson>,
    chosen: Vec<&'a InjectableLesson>,
    limit: usize,
}

impl<'a> Picked<'a> {
    async fn above(
        self,
        floor: Option<&Decider>,
        context: &supply_floor::Context<'_>,
    ) -> (usize, Vec<&'a InjectableLesson>) {
        let Some(decider) = floor else {
            return (self.chosen.len(), self.chosen);
        };
        let mut asked = self.approved;
        for lesson in self.chosen {
            if !asked.iter().any(|approved| approved.id == lesson.id) {
                asked.push(lesson);
            }
        }
        let count = asked.len();
        let mut kept = supply_floor::keep_above_floor(decider, context, asked).await;
        kept.truncate(self.limit);
        (count, kept)
    }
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

    if !matches!(turn_origin, TurnOrigin::Primary | TurnOrigin::PrimaryFirst) {
        return CountedLessons::skipped();
    }
    let relevance = &snapshot.relevance;
    relevance.want_state(session_id, &ask.query, &ask.newest_prompt);
    let Some(cues) = Cues::ready(relevance, session_id, ask, is_tool_loop) else {
        return CountedLessons::skipped();
    };
    let (candidates, mut tally) =
        proxy_candidates(snapshot, session_id, project_id, floor.is_some());
    let selection = relevance.select_counted(
        &candidates,
        Ask {
            session: session_id,
            query: cues.query,
            step: cues.step,
            limit: cfg.max_lessons_to_inject,
            audience,
        },
    );
    tally.ranked(&selection);
    let picked = Picked {
        approved: supply_floor::approved_in_turn(session_id, &ask.query, &candidates),
        chosen: selection.chosen,
        limit: cfg.max_lessons_to_inject,
    };
    let text = cues.told_to_jev();
    let context =
        supply_floor::Context::for_request(session_id, request_id, &text).in_turn(&ask.query);
    let (asked, all_lessons) = picked.above(floor, &context).await;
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
