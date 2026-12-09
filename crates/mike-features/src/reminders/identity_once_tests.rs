use uuid::Uuid;

use super::client_context::workspace_identity_block;
use crate::api::workspace::briefing::{BriefingContext, build_briefing_parts};
use crate::store::persistence::roster_side_call::SIDE_CALL_SOURCE;

#[derive(Clone)]
struct Seat {
    name: &'static str,
    role: &'static str,
    instructions: &'static str,
    goal: &'static str,
    goal_source: &'static str,
    next_steps: &'static str,
}

const SEAT: Seat = Seat {
    name: "observer-1",
    role: "observer",
    instructions: "watch the fleet",
    goal: "ship phase 1",
    goal_source: SIDE_CALL_SOURCE,
    next_steps: "write the tests",
};

fn identity(session: Uuid, seat: &Seat) -> Option<String> {
    let briefing = build_briefing_parts(BriefingContext {
        project_display: "proj",
        project_path: "/repo",
        self_session_uuid: session,
        registered_via: "hook",
        name: Some(seat.name),
        role: Some(seat.role),
        instructions: Some(seat.instructions),
        goal: Some(seat.goal),
        goal_source: Some(seat.goal_source),
        next_steps: Some(seat.next_steps),
        roster: &[],
        now: chrono::Utc::now(),
        fleet_seat: false,
    });
    workspace_identity_block(&session.to_string(), &briefing).map(|block| block.text)
}

fn session_holding(seat: &Seat) -> anyhow::Result<Uuid> {
    let session = Uuid::new_v4();
    let Some(text) = identity(session, seat) else {
        anyhow::bail!("a session that holds nothing gets its identity");
    };
    let id = session.to_string();
    let body = serde_json::json!({
        "thread": {"type": "create"},
        "messages": [{"role": "user", "content": [{"type": "text", "text": text}]}]
    })
    .to_string()
    .into_bytes();
    crate::held_blocks::observe(&id, 1000, &body, &body);
    Ok(session)
}

#[test]
fn the_same_identity_is_not_sent_twice_in_one_thread_root() -> anyhow::Result<()> {
    let session = session_holding(&SEAT)?;
    assert_eq!(identity(session, &SEAT), None);
    Ok(())
}

#[test]
fn a_side_call_goal_rewrite_does_not_send_the_identity_again() -> anyhow::Result<()> {
    let session = session_holding(&SEAT)?;
    let rewritten = Seat {
        goal: "ship phase 1 and the docs",
        ..SEAT
    };
    assert_eq!(identity(session, &rewritten), None);
    Ok(())
}

#[test]
fn a_side_call_next_steps_rewrite_does_not_send_the_identity_again() -> anyhow::Result<()> {
    let session = session_holding(&SEAT)?;
    let rewritten = Seat {
        next_steps: "review the diff",
        ..SEAT
    };
    assert_eq!(identity(session, &rewritten), None);
    Ok(())
}

#[test]
fn a_new_name_sends_the_identity_again() -> anyhow::Result<()> {
    let session = session_holding(&SEAT)?;
    let renamed = Seat {
        name: "observer-2",
        ..SEAT
    };
    let Some(text) = identity(session, &renamed) else {
        anyhow::bail!("a renamed session is told its new name");
    };
    assert!(text.contains("named \"observer-2\""), "{text}");
    Ok(())
}

#[test]
fn a_new_role_sends_the_identity_again() -> anyhow::Result<()> {
    let session = session_holding(&SEAT)?;
    let moved = Seat {
        role: "reviewer",
        ..SEAT
    };
    let Some(text) = identity(session, &moved) else {
        anyhow::bail!("a session given a new role is told it");
    };
    assert!(text.contains("role reviewer"), "{text}");
    Ok(())
}

#[test]
fn new_instructions_send_the_identity_again() -> anyhow::Result<()> {
    let session = session_holding(&SEAT)?;
    let instructed = Seat {
        instructions: "watch the deploy",
        ..SEAT
    };
    let Some(text) = identity(session, &instructed) else {
        anyhow::bail!("a session given new instructions is told them");
    };
    assert!(
        text.contains("Your instructions: watch the deploy"),
        "{text}"
    );
    Ok(())
}

#[test]
fn a_goal_set_with_set_session_goal_sends_the_identity_again() -> anyhow::Result<()> {
    let session = session_holding(&SEAT)?;
    let set = Seat {
        goal: "land the migration",
        goal_source: "mcp",
        ..SEAT
    };
    let Some(text) = identity(session, &set) else {
        anyhow::bail!("a goal set with set_session_goal is a reason to send the identity");
    };
    assert!(
        text.contains("Your stated goal: land the migration"),
        "{text}"
    );
    assert!(text.contains("Next steps: write the tests"), "{text}");
    Ok(())
}

#[test]
fn a_compaction_sends_the_identity_again() -> anyhow::Result<()> {
    let session = session_holding(&SEAT)?;
    let id = session.to_string();
    let compacted = serde_json::json!({
        "thread": {"type": "create"},
        "messages": [{"role": "user", "content": "This session is being continued from a previous conversation."}]
    })
    .to_string()
    .into_bytes();
    crate::held_blocks::observe(&id, 2000, &compacted, &compacted);
    assert!(identity(session, &SEAT).is_some());
    Ok(())
}
