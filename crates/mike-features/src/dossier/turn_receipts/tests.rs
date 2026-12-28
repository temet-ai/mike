use super::effect::ShipKind;
use super::{
    CALLS_MISSING, Call, CallResult, CheckResult, GitEvent, NO_RESULT, Proof, RESULT_UNCLEAR,
    Receipts, Settled, UNKNOWN_COMMAND,
};

fn bash(use_id: i64, command: &str, output: &str, is_error: bool) -> Call {
    Call {
        use_id,
        tool_name: "Bash".to_owned(),
        command: Some(command.to_owned()),
        result: Some(CallResult {
            text: output.to_owned(),
            is_error,
        }),
        ..Call::default()
    }
}

fn edit(use_id: i64, path: &str) -> Call {
    Call {
        use_id,
        tool_name: "Edit".to_owned(),
        file_path: Some(path.to_owned()),
        result: Some(CallResult {
            text: "updated".to_owned(),
            is_error: false,
        }),
        ..Call::default()
    }
}

fn receipts(calls: &[Call]) -> Receipts {
    Receipts::of(calls, calls.len())
}

fn check_result(call: Call) -> Option<CheckResult> {
    receipts(&[call]).check.map(|check| check.result)
}

#[test]
fn a_turn_without_tools_checked_and_shipped_nothing() {
    let found = receipts(&[]);
    assert_eq!(found.checked, Settled::DidNot);
    assert_eq!(found.shipped, Settled::DidNot);
}

#[test]
fn a_turn_whose_calls_are_not_all_captured_stays_unknown() {
    let found = Receipts::of(&[], 2);
    assert_eq!(found.checked, Settled::Unknown(CALLS_MISSING));
    assert_eq!(found.shipped, Settled::Unknown(CALLS_MISSING));
}

#[test]
fn a_check_that_returned_is_a_receipt_with_the_result_it_can_prove() {
    assert_eq!(
        check_result(bash(1, "cd /x && cargo test", "ok", false)),
        Some(CheckResult::Passed)
    );
    assert_eq!(
        check_result(bash(1, "cd /x && cargo test", "Exit code 101", true)),
        Some(CheckResult::Failed)
    );
    assert_eq!(
        check_result(bash(1, "cargo test 2>&1 | tail -3", "3 failed", false)),
        Some(CheckResult::Hidden),
        "the pipe hides the exit code"
    );
}

fn proof(command: &str, output: &str, is_error: bool) -> Option<(CheckResult, Option<Proof>)> {
    let check = receipts(&[bash(1, command, output, is_error)]).check?;
    Some((check.result, check.proven_by))
}

#[test]
fn a_shell_that_keeps_the_exit_code_proves_a_check_behind_a_filter() {
    let passed = Some((CheckResult::Passed, Some(Proof::ExitCode)));
    for command in [
        "set -o pipefail; cargo test 2>&1 | tail -3",
        "set -euo pipefail\ncd /x\ncargo test 2>&1 | tail -3\necho done",
        "set -e; cargo test; git status --short",
        "setopt pipefail; cargo test | tail -3",
        "test -d x || exit 1; cargo test",
    ] {
        assert_eq!(proof(command, "ok", false), passed, "{command}");
    }
}

#[test]
fn a_shell_that_loses_the_exit_code_leaves_the_result_hidden() {
    let hidden = Some((CheckResult::Hidden, None));
    for command in [
        "cargo test | tail -3",
        "set -e; cargo test | tail -3; echo done",
        "set -e; cargo test && echo ok; echo done",
        "(set -e; ls); cargo test; echo done",
        "set -e; set +e; cargo test; echo done",
        "! cargo test",
        "if cargo test; then echo ok; fi",
        "echo $(cargo test)",
        "set -o pipefail; echo \"`cargo test`\"",
        "cargo test; true",
    ] {
        let found = proof(command, "ok", false);
        assert!(found == hidden || found.is_none(), "{command}: {found:?}");
    }
    let refused = proof("set -o pipefail; cargo test | grep x", "Exit code 1", true);
    assert_eq!(refused, hidden, "grep fails too when it finds nothing");
    let earlier = proof("set -e; ./prepare.sh; cargo test", "Exit code 2", true);
    assert_eq!(earlier, None, "the step before it may have ended the shell");
}

#[test]
fn a_check_that_an_earlier_step_may_have_kept_from_running_is_not_one() {
    for command in [
        "test -d x || exit 0; cargo test",
        "set -e; cd x && cargo test; echo done",
        "f() { cargo test; }; set -e; echo done",
    ] {
        let found = proof(command, "", false);
        assert!(
            !matches!(found, Some((CheckResult::Passed, _))),
            "{command}: {found:?}"
        );
    }
}

#[test]
fn a_saved_status_and_the_tools_own_summary_settle_what_the_filter_hides() {
    let saved = "cargo test > /tmp/log 2>&1; echo \"exit $?\"";
    assert_eq!(
        proof(saved, "exit 0", false),
        Some((CheckResult::Passed, Some(Proof::SavedStatus)))
    );
    assert_eq!(
        proof(saved, "exit 101", false),
        Some((CheckResult::Failed, Some(Proof::SavedStatus)))
    );
    let summary = "Summary [ 1.0s] 4 tests run: 4 passed, 0 skipped";
    assert_eq!(
        proof("cargo nextest run 2>&1 | tail -3", summary, false),
        Some((CheckResult::Passed, Some(Proof::Output)))
    );
    let contradicts = "cargo nextest run > /tmp/l; echo \"exit $?\"; tail -3 /tmp/l";
    assert_eq!(
        proof(contradicts, &format!("exit 100\n{summary}"), false),
        Some((CheckResult::Hidden, None))
    );
}

#[test]
fn a_proven_check_behind_a_filter_verifies_the_final_state() {
    let summary = "Summary [ 1.0s] 4 tests run: 4 passed, 0 skipped";
    let check = || bash(2, "cargo nextest run 2>&1 | tail -3", summary, false);
    let after = receipts(&[edit(1, "/repo/src/a.rs"), check()]);
    assert!(after.passed_on_the_final_state());
    let before = receipts(&[check(), edit(3, "/repo/src/a.rs")]);
    assert!(!before.passed_on_the_final_state());
}

#[test]
fn a_check_that_may_not_have_run_settles_nothing() {
    let skipped = receipts(&[bash(1, "make x && cargo test", "Exit code 2", true)]);
    assert_eq!(skipped.checked, Settled::Unknown(UNKNOWN_COMMAND));
    let pending = receipts(&[bash(
        1,
        "cargo test",
        "Command running in background with ID: b1",
        false,
    )]);
    assert_eq!(pending.checked, Settled::Unknown(NO_RESULT));
    let or = receipts(&[bash(1, "test -d x || cargo test", "", false)]);
    assert_eq!(or.checked, Settled::Unknown(RESULT_UNCLEAR));
}

#[test]
fn a_check_a_hook_refused_did_not_run() {
    let refused = "PreToolUse hook error: raw cargo is refused here, use scripts/cx";
    for command in ["cargo test", "cd /x && cargo test"] {
        let found = receipts(&[bash(1, command, refused, true)]);
        assert_eq!(found.checked, Settled::Unknown(RESULT_UNCLEAR), "{command}");
    }
    let failed = receipts(&[bash(1, "cargo test; echo", "Exit code 101\n1 failed", true)]);
    assert_eq!(
        failed.check.map(|check| check.result),
        Some(CheckResult::Hidden)
    );
}

#[test]
fn a_check_before_the_last_edit_did_not_see_the_final_state() {
    let check = || bash(1, "cargo test", "ok", false);
    let code = receipts(&[check(), edit(2, "/repo/src/a.rs")]);
    assert_eq!(code.checked, Settled::Happened);
    assert!(!code.passed_on_the_final_state());
    let note = receipts(&[check(), edit(2, "/repo/NOTES.md")]);
    assert!(note.passed_on_the_final_state());
    let again = receipts(&[check(), edit(2, "/repo/src/a.rs"), check()]);
    assert!(again.passed_on_the_final_state());
}

#[test]
fn a_shipment_counts_when_the_command_or_its_output_proves_it() {
    let push = "To github.com:a/b.git\n   1a2b3c4..5d6e7f8  main -> main\n";
    let found = receipts(&[bash(
        7,
        "git commit -qm x; git push 2>&1 | tail -3",
        push,
        false,
    )]);
    assert_eq!(found.shipped, Settled::Happened);
    assert_eq!(found.ships[0].kind, ShipKind::Push);
    let quiet = receipts(&[bash(7, "git add -A && git commit -qm x", "", false)]);
    assert_eq!(quiet.ships[0].kind, ShipKind::Commit);
}

#[test]
fn a_refused_shipment_is_no_shipment() {
    let rejected = " ! [rejected]        main -> main (fetch first)\nerror: failed to push";
    let found = receipts(&[bash(1, "git push 2>&1 | tail -3", rejected, false)]);
    assert_eq!(found.shipped, Settled::DidNot);
    let nothing = "nothing to commit, working tree clean";
    let empty = receipts(&[bash(1, "git commit -m x | cat", nothing, false)]);
    assert_eq!(empty.shipped, Settled::DidNot);
}

#[test]
fn a_shipment_whose_output_says_nothing_stays_unknown() {
    let found = receipts(&[bash(1, "git push 2>&1 | grep x", "", false)]);
    assert_eq!(found.shipped, Settled::Unknown(RESULT_UNCLEAR));
}

#[test]
fn a_git_event_named_by_a_call_proves_what_the_command_hides() {
    let mut call = bash(9, "./ship.sh", "done", false);
    call.git_events = vec![GitEvent {
        id: 44,
        kind: ShipKind::Push,
    }];
    let found = receipts(&[call]);
    assert_eq!(found.shipped, Settled::Happened);
    assert_eq!(found.ships[0].git_event, Some(44));
    assert_eq!(found.checked, Settled::Unknown(UNKNOWN_COMMAND));
}

#[test]
fn a_command_that_only_mentions_a_check_or_a_push_is_neither() {
    let command = "rg 'cargo test' . | head -5 && echo \"git push\"";
    let found = receipts(&[bash(1, command, "git push\ncargo test", false)]);
    assert_eq!(found.checked, Settled::DidNot);
    assert_eq!(found.shipped, Settled::DidNot);
}

#[test]
fn a_refused_call_ran_nothing() {
    let refused = "The user doesn't want to proceed with this tool use. Stop.";
    let found = receipts(&[bash(1, "git push", refused, true)]);
    assert_eq!(found.shipped, Settled::DidNot);
}

#[test]
fn a_call_without_an_exit_code_proves_only_what_its_output_shows() {
    let codex = |command: &str, output: &str| Call {
        hides_its_exit_code: true,
        ..bash(1, command, output, false)
    };
    let tested = receipts(&[codex("cargo test", "ok")]);
    assert_eq!(
        tested.check.map(|check| check.result),
        Some(CheckResult::Hidden)
    );
    let quiet = receipts(&[codex("git push -q", "")]);
    assert_eq!(quiet.shipped, Settled::Unknown(RESULT_UNCLEAR));
    let shown = receipts(&[codex("git commit -m x", "[main 1a2b3c4] x")]);
    assert_eq!(shown.shipped, Settled::Happened);
}

#[test]
fn a_command_inside_quotes_leaves_open_what_it_may_have_done() {
    let unknown = Settled::Unknown(UNKNOWN_COMMAND);
    for (command, checked, shipped) in [
        (
            "out=\"$(cargo test 2>&1)\"; echo \"$out\"",
            unknown,
            Settled::DidNot,
        ),
        ("echo \"$(git push)\"", Settled::DidNot, unknown),
        ("cat <<EOF\n$(git push)\nEOF", Settled::DidNot, unknown),
        ("echo \"$(./report.sh | tail -1)\"", unknown, unknown),
        (
            "cd \"$(git rev-parse --show-toplevel)\" && ls",
            Settled::DidNot,
            Settled::DidNot,
        ),
        ("echo '$(git push)'", Settled::DidNot, Settled::DidNot),
    ] {
        let found = receipts(&[bash(1, command, "", false)]);
        assert_eq!(
            (found.checked, found.shipped),
            (checked, shipped),
            "{command}"
        );
    }
}

#[test]
fn a_command_inside_quotes_keeps_the_proof_of_the_check_beside_it() {
    let passed = Some((CheckResult::Passed, Some(Proof::ExitCode)));
    let command = "cd \"$(git rev-parse --show-toplevel)\" && cargo test";
    assert_eq!(proof(command, "ok", false), passed);
    let failed = Some((CheckResult::Failed, Some(Proof::ExitCode)));
    assert_eq!(proof(command, "Exit code 101", true), failed);
    let summary = "Summary [ 1.0s] 4 tests run: 4 passed, 0 skipped";
    for older in [
        "echo \"$(cat old.log)\"",
        "old=\"$(cat old.log)\"; echo \"$old\"",
    ] {
        let command = format!("cargo nextest run | tail -3; {older}");
        assert_eq!(
            proof(&command, summary, false),
            Some((CheckResult::Hidden, None)),
            "{older}"
        );
    }
}
