use super::detours::{Detour, detours};
use super::steps::Step;
use super::test_steps::bash;

const STALL: &str = "Command did not complete within its 20s timeout and was moved to the background (ID: b1). Output is being written to: /t/b1.output";

fn found(steps: &[Step]) -> Vec<Detour> {
    detours(&steps.iter().collect::<Vec<_>>())
}

fn stalled() -> Step {
    bash(
        1,
        "curl -X POST http://box:80/message; take-picture | tail -2",
        STALL,
    )
}

#[test]
fn detours_join_a_stall_with_the_other_program_that_answered() {
    let all = found(&[
        stalled(),
        bash(2, "curl http://box:80/state", "200"),
        bash(3, "curl http://box:80/message; ps", "sent"),
        bash(4, "bus-monitor & curl http://box:80/message", "signal seen"),
    ]);
    assert_eq!(
        all,
        [Detour {
            attempt: 0,
            between: vec![2],
            success: 3
        }]
    );
}

#[test]
fn detours_need_the_same_target_and_an_answer() {
    let other_target = bash(2, "bus-monitor http://box:80/other", "signal");
    let silent = bash(3, "bus-monitor http://box:80/message", "  ");
    assert!(found(&[stalled(), other_target, silent]).is_empty());
}

#[test]
fn detours_stop_at_the_end_of_the_turn() {
    let later = Step {
        turn_id: Some(2),
        ..bash(2, "bus-monitor http://box:80/message", "signal")
    };
    assert!(found(&[stalled(), later]).is_empty());
}

#[test]
fn detours_do_not_count_everyday_programs_as_another_way() {
    let again = bash(2, "sleep 2; curl http://box:80/message | head -1", "sent");
    assert!(found(&[stalled(), again]).is_empty());
}
