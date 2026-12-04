use crate::conversation::{EarlierTurns, WHOLE_BODY};
use crate::extract::request::TurnOrigin;
use crate::lesson_worker::{InjectableLesson, LessonSnapshot};
use crate::llm::decisions::point::Decider;
use crate::proxy::remote_control::inject::PushDeps;
use crate::store::models::{ReminderSource, RequestId};

use super::supply_floor::rows::keep_rows;
use super::supply_floor::{Candidate, Context};
use super::{RemindersOutcome, push_or_append_reminder};

pub struct AgentLessonsRequest<'a> {
    pub body_bytes: &'a [u8],
    pub session_id: &'a str,
    pub subagent_persona: Option<&'a str>,
    pub turn_origin: &'a TurnOrigin,
    pub snapshot: &'a LessonSnapshot,
    pub agent_lessons_enabled: bool,
    pub request_id: RequestId,
    pub push_deps: &'a PushDeps,
}

pub async fn apply_agent_lessons(req: AgentLessonsRequest<'_>) -> RemindersOutcome {
    apply_agent_lessons_with_floor(req, &WHOLE_BODY, None).await
}

fn lesson_candidate<'a>(lesson: &'a &InjectableLesson) -> Candidate<'a> {
    Candidate {
        id: lesson.id,
        kind: &lesson.kind,
        text: &lesson.text,
    }
}

pub async fn apply_agent_lessons_with_floor(
    req: AgentLessonsRequest<'_>,
    earlier: &EarlierTurns,
    floor: Option<&Decider>,
) -> RemindersOutcome {
    let AgentLessonsRequest {
        body_bytes,
        session_id,
        subagent_persona,
        turn_origin,
        snapshot,
        agent_lessons_enabled,
        request_id,
        push_deps,
    } = req;

    if !agent_lessons_enabled || !matches!(turn_origin, TurnOrigin::Subagent) {
        return RemindersOutcome::Unchanged;
    }

    let persona = subagent_persona.filter(|p| !p.is_empty());
    let resolved = persona.and_then(|p| Some((p, snapshot.resolve_persona(p)?)));
    let served_by_client = persona
        .is_some_and(|p| snapshot.agent_lesson_served_by_client(session_id, p))
        || resolved.is_none() && snapshot.session_agent_lessons_served_by_client(session_id);
    if served_by_client {
        return RemindersOutcome::Suppressed {
            reason: "served_by_client",
        };
    }

    let Some((persona, agent_id)) = resolved else {
        return RemindersOutcome::Unchanged;
    };

    let lessons = snapshot.agent_lessons_for(agent_id);
    if lessons.is_empty() || !snapshot.mark_agent_lesson_injected(session_id, persona) {
        return RemindersOutcome::Unchanged;
    }

    let context_text = super::session_lessons_query::conversation_query(body_bytes, earlier).0;
    let context = Context::for_request(session_id, request_id, &context_text);
    let lessons = keep_rows(floor, &context, lessons.iter().collect(), lesson_candidate).await;
    if lessons.is_empty() {
        return RemindersOutcome::Unchanged;
    }

    let injectable: Vec<(String, String)> = lessons
        .iter()
        .map(|l| (l.kind.clone(), l.text.clone()))
        .collect();
    let Some(reminder_text) = build_agent_lessons_reminder_text(persona, &injectable) else {
        return RemindersOutcome::Unchanged;
    };

    push_or_append_reminder(super::PushOrAppendRequest {
        push_deps,
        session_id,
        body_bytes,
        source: ReminderSource::Lesson,
        reminder_text,
        source_finding_ids: lessons.iter().map(|l| l.id).collect(),
        source_request_id: 0,
        request_id,
    })
    .await
}

#[derive(Debug, PartialEq, Eq)]
pub struct AgentLessonsAnswer {
    pub agent_id: Option<i64>,
    pub lesson_ids: Vec<i64>,
    pub text: Option<String>,
}

pub fn agent_lessons_answer(
    snapshot: &LessonSnapshot,
    session_id: &str,
    agent_type: &str,
) -> AgentLessonsAnswer {
    let Some(agent_id) = snapshot.resolve_persona(agent_type) else {
        return AgentLessonsAnswer {
            agent_id: None,
            lesson_ids: Vec::new(),
            text: None,
        };
    };
    snapshot.mark_agent_lesson_served_by_client(session_id, agent_type);
    let lessons = snapshot.agent_lessons_for(agent_id);
    let injectable: Vec<(String, String)> = lessons
        .iter()
        .map(|l| (l.kind.clone(), l.text.clone()))
        .collect();
    AgentLessonsAnswer {
        agent_id: Some(agent_id),
        lesson_ids: lessons.iter().map(|l| l.id).collect(),
        text: build_agent_lessons_reminder_text(agent_type, &injectable),
    }
}

fn build_agent_lessons_reminder_text(
    persona: &str,
    lessons: &[(String, String)],
) -> Option<String> {
    if lessons.is_empty() {
        return None;
    }
    let label = sanitize_persona_label(persona);
    let mut out = String::new();
    out.push_str(&format!(
        "Lessons recorded for agent \"{label}\" from prior sessions:\n"
    ));
    for (kind, text) in lessons {
        let kind_s = sanitize_persona_label(kind);
        out.push_str("- [");
        out.push_str(&kind_s);
        out.push_str("] ");
        out.push_str(text.trim());
        out.push('\n');
    }
    out.pop();
    Some(crate::wire::system_reminder::block(
        crate::wire::system_reminder::Producer::AgentLessons,
        &out,
    ))
}

fn sanitize_persona_label(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
