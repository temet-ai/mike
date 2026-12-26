use chrono::{DateTime, TimeDelta, Utc};

use super::evidence::{SavedLesson, SessionEvidence, Turn};
use super::steps::Step;
use crate::learning_audit::fetch::Window;

pub(super) fn at(minute: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + TimeDelta::minutes(minute)
}

pub(super) fn window(start: i64, end: i64) -> Window {
    Window {
        start: at(start),
        end: at(end),
    }
}

pub(super) fn bash(request: i64, command: &str, output: &str) -> Step {
    Step {
        id: request,
        session_id: 1,
        request_id: request,
        requested_at: at(request),
        turn_id: Some(1),
        agent_instance_id: None,
        tool_name: "Bash".to_owned(),
        command: command.to_owned(),
        file_path: String::new(),
        failed: Some(false),
        output: Some(output.to_owned()),
        answered_at: Some(at(request)),
    }
}

pub(super) fn edit(request: i64) -> Step {
    Step {
        tool_name: "Edit".to_owned(),
        file_path: "/work/app/src/lib.rs".to_owned(),
        ..bash(request, "", "")
    }
}

pub(super) fn failing(step: Step) -> Step {
    Step {
        failed: Some(true),
        ..step
    }
}

pub(super) fn by_agent(agent: i64, step: Step) -> Step {
    Step {
        agent_instance_id: Some(agent),
        ..step
    }
}

pub(super) fn turn(id: i64, requests: std::ops::RangeInclusive<i64>) -> Turn {
    Turn {
        id,
        session_id: 1,
        start_request_id: *requests.start(),
        end_request_id: *requests.end(),
        closed_at: Some(at(*requests.end())),
        reaction: None,
        delivery: None,
        evidence_quality: None,
        judged_at: None,
        change_request_id: None,
        changer: None,
        observation_request_id: None,
        observation_use_id: None,
        observation_at: None,
        observer: None,
        session_uuid: "session".to_owned(),
        project_id: 7,
        project_path: "/work/app".to_owned(),
    }
}

pub(super) fn accepted(turn: Turn, judged: i64) -> Turn {
    Turn {
        reaction: Some("accepted".to_owned()),
        delivery: Some("delivered".to_owned()),
        evidence_quality: Some("verified".to_owned()),
        judged_at: Some(at(judged)),
        ..turn
    }
}

pub(super) fn lesson(id: i64, request: i64, text: &str) -> SavedLesson {
    SavedLesson {
        id,
        session_id: 1,
        text: text.to_owned(),
        saved_request_id: Some(request),
    }
}

pub(super) fn session(steps: Vec<Step>, turns: Vec<Turn>) -> SessionEvidence {
    SessionEvidence {
        steps,
        turns,
        lessons: Vec::new(),
    }
}
