use super::{DIRECT, MOVE_IN_DOUBT, Made, Outcome, READ};
use crate::analysis::judge::cues::Fact::{Check, Shipment};
use crate::dossier::turn_receipts::effect::ShipKind;
use crate::dossier::turn_receipts::{CALLS_MISSING, Call, GitEvent, UNKNOWN_COMMAND};
use crate::turn_examples::tests::bash;

fn found(source: &'static str, happened: bool, tool_uses: &[i64]) -> Result<Outcome, &'static str> {
    Ok(Outcome {
        source,
        happened,
        tool_uses: tool_uses.to_vec(),
    })
}

fn made(calls: Vec<Call>) -> Made {
    Made {
        calls,
        ..Made::default()
    }
}

fn pushed_by(command: &str) -> Call {
    let event = GitEvent {
        id: 9,
        kind: ShipKind::Push,
    };
    Call {
        git_events: vec![event],
        ..bash(command, "done")
    }
}

#[test]
fn a_push_the_call_printed_is_direct_and_says_nothing_about_a_check() {
    let made = made(vec![pushed_by("./ship.sh")]);
    assert_eq!(made.outcome(1, Shipment), found(DIRECT, true, &[71]));
    assert_eq!(made.outcome(1, Check), Err(UNKNOWN_COMMAND));
}

#[test]
fn a_move_only_ranked_to_the_session_is_the_weaker_source() {
    let likely = Made {
        likely_moved_by: Some(5),
        has_a_doubtful_move: true,
        ..made(vec![bash("./ship.sh", "done")])
    };
    assert_eq!(likely.outcome(1, Shipment), found(READ, true, &[5]));
    assert_eq!(likely.outcome(1, Check), Err(UNKNOWN_COMMAND));
}

#[test]
fn readers_prove_both_facts_unless_a_move_is_in_doubt() {
    let mut quiet = made(vec![bash("git status", "clean")]);
    assert_eq!(quiet.outcome(1, Shipment), found(DIRECT, false, &[]));
    assert_eq!(quiet.outcome(1, Check), found(DIRECT, false, &[]));
    quiet.has_a_doubtful_move = true;
    assert_eq!(quiet.outcome(1, Shipment), Err(MOVE_IN_DOUBT));
    assert_eq!(quiet.outcome(1, Check), found(DIRECT, false, &[]));
}

#[test]
fn a_looser_reading_never_passes_for_a_direct_one() {
    let unpacked = made(vec![bash("tar -xf a.tar", "")]);
    assert_eq!(unpacked.outcome(1, Shipment), found(READ, false, &[]));
    let mut gate = made(vec![bash("./gate.sh", "")]);
    gate.printed_by = Some(71);
    assert_eq!(gate.outcome(1, Check), found(READ, true, &[71]));
    assert_eq!(gate.outcome(1, Shipment), Err(UNKNOWN_COMMAND));
}

#[test]
fn the_calls_of_a_subagent_do_not_stand_in_for_a_missing_one() {
    let with_an_agent = Made {
        of_agents: 1,
        ..made(vec![bash("git status", ""), bash("ls", "")])
    };
    assert_eq!(
        with_an_agent.outcome(1, Shipment),
        found(DIRECT, false, &[])
    );
    assert_eq!(with_an_agent.outcome(2, Shipment), Err(CALLS_MISSING));
}
