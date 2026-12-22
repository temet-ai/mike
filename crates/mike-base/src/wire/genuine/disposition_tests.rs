use super::disposition::{LaneFacts, TurnDisposition, carries_prompt_marker, turn_disposition};
use super::{PromptClass, PromptKind};

fn class(kind: PromptKind) -> PromptClass {
    PromptClass::new(kind, None)
}

fn primary(kind: PromptKind) -> TurnDisposition {
    turn_disposition(
        &LaneFacts {
            turn_origin: "primary",
            is_user_prompt_type: true,
            has_agent_id: false,
        },
        &class(kind),
    )
}

#[test]
fn non_primary_lanes_attach() {
    for origin in [
        "subagent",
        "workflow_subagent",
        "title_sidecar",
        "next_input_suggestion_sidecar",
    ] {
        let lane = LaneFacts {
            turn_origin: origin,
            is_user_prompt_type: true,
            has_agent_id: false,
        };
        assert_eq!(
            turn_disposition(&lane, &class(PromptKind::Genuine)),
            TurnDisposition::Attach
        );
    }
}

fn tool_loop(turn_origin: &str, has_agent_id: bool, kind: PromptKind) -> TurnDisposition {
    turn_disposition(
        &LaneFacts {
            turn_origin,
            is_user_prompt_type: false,
            has_agent_id,
        },
        &class(kind),
    )
}

#[test]
fn primary_tool_loop_operator_class_is_prompt_in_loop() {
    for origin in ["primary", "primary_first"] {
        assert_eq!(
            tool_loop(origin, false, PromptKind::Genuine),
            TurnDisposition::PromptInLoop
        );
    }
}

#[test]
fn launcher_class_opens_a_launcher_turn_from_a_prompt_and_from_a_loop() {
    assert_eq!(
        primary(PromptKind::LauncherPrompt),
        TurnDisposition::LauncherTurn
    );
    let in_loop = tool_loop("primary", false, PromptKind::LauncherPrompt);
    assert_eq!(in_loop, TurnDisposition::LauncherPromptInLoop);
    assert_eq!(
        in_loop.opens_from_loop(),
        Some(TurnDisposition::LauncherTurn)
    );
    assert_eq!(
        TurnDisposition::PromptInLoop.opens_from_loop(),
        Some(TurnDisposition::OperatorTurn)
    );
    assert_eq!(TurnDisposition::Attach.opens_from_loop(), None);
}

#[test]
fn primary_tool_loop_machine_class_attaches() {
    for kind in [
        PromptKind::Empty,
        PromptKind::TaskNotification,
        PromptKind::HookFeedback,
        PromptKind::ToolLoaded,
        PromptKind::AgentLineage,
        PromptKind::SessionRecap,
    ] {
        assert_eq!(tool_loop("primary", false, kind), TurnDisposition::Attach);
    }
}

#[test]
fn primary_tool_loop_with_agent_id_attaches() {
    assert_eq!(
        tool_loop("primary", true, PromptKind::Genuine),
        TurnDisposition::Attach
    );
}

#[test]
fn subagent_tool_loop_operator_class_attaches() {
    assert_eq!(
        tool_loop("subagent", false, PromptKind::Genuine),
        TurnDisposition::Attach
    );
}

#[test]
fn carries_prompt_marker_interrupt_and_mid_turn_hold() {
    assert!(carries_prompt_marker(
        "[Request interrupted by user] merge them"
    ));
    assert!(carries_prompt_marker(
        "  [Request interrupted by user for tool use]stop"
    ));
    assert!(carries_prompt_marker(
        "The user sent a new message while you were working:\nwait"
    ));
    assert!(!carries_prompt_marker(
        "Base directory for this skill: /home/x/.claude/skills/deploy"
    ));
    assert!(!carries_prompt_marker("please add a retry"));
}

#[test]
fn turn_disposition_checks_agent_id_before_class() {
    let lane = LaneFacts {
        turn_origin: "primary",
        is_user_prompt_type: true,
        has_agent_id: true,
    };
    assert_eq!(
        turn_disposition(&lane, &class(PromptKind::PeerMessage)),
        TurnDisposition::Attach
    );
    assert_eq!(
        turn_disposition(&lane, &class(PromptKind::Genuine)),
        TurnDisposition::Attach
    );
}

#[test]
fn primary_user_prompt_follows_the_class() {
    assert_eq!(primary(PromptKind::Genuine), TurnDisposition::OperatorTurn);
    assert_eq!(
        primary(PromptKind::LoopWakeup),
        TurnDisposition::MachineSegment
    );
    assert_eq!(
        primary(PromptKind::HookFeedback),
        TurnDisposition::MachineSegment
    );
    assert_eq!(primary(PromptKind::Empty), TurnDisposition::MachineSegment);
    assert_eq!(primary(PromptKind::AgentLineage), TurnDisposition::Attach);
    assert_eq!(primary(PromptKind::ActivityLabel), TurnDisposition::Ignore);
    assert_eq!(primary(PromptKind::SessionRecap), TurnDisposition::Ignore);
}
