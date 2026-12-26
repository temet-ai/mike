use chrono::Utc;
use serde_json::json;

use super::*;

#[test]
fn state_reports_each_candidates_edits_and_whether_the_text_is_in_the_file() {
    let calls = vec![edit(3, "alpha"), edit(7, "beta")];
    let runs = vec![run(7)];
    let facts = Facts {
        path: "src/a.rs",
        calls: &calls,
        runs: &runs,
        after: Some("alpha only"),
        changed: now_window(),
    };
    let state = state(&[3, 7], &[facts]);
    let first = &state["candidate_sessions"][0];
    let second = &state["candidate_sessions"][1];
    assert_eq!(first["id"], "s3");
    assert_eq!(
        first["edit_tool_calls_naming_the_file"][0]["its_text_is_in_the_final_file"],
        true
    );
    assert_eq!(
        second["edit_tool_calls_naming_the_file"][0]["its_text_is_in_the_final_file"],
        false
    );
    assert_eq!(
        second["shell_commands_running_in_the_checkout"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
}

#[test]
fn state_with_shell_runs_shows_each_command_and_the_change_window() {
    let runs = vec![ShellRun {
        command: Some("git worktree remove .claude/worktrees/x".to_owned()),
        ..run(7)
    }];
    let facts = Facts {
        path: "/work/alpha",
        calls: &[],
        runs: &runs,
        after: None,
        changed: now_window(),
    };
    let state = state(&[3, 7], &[facts]);
    assert_eq!(
        state["candidate_sessions"][1]["shell_commands_running_in_the_checkout"][0]["command"],
        "git worktree remove .claude/worktrees/x"
    );
    assert!(state.get("changed_between").is_none());
}

#[test]
fn state_computes_the_time_order_in_code_and_sends_no_raw_timestamps() {
    let now = Utc::now();
    let changed = Window {
        from: now - chrono::Duration::seconds(10),
        to: now,
    };
    let inside = EditCall {
        ran_from: now - chrono::Duration::seconds(5),
        ran_to: Some(now - chrono::Duration::seconds(3)),
        ..edit(3, "alpha")
    };
    let before = EditCall {
        ran_from: now - chrono::Duration::seconds(60),
        ran_to: Some(now - chrono::Duration::seconds(40)),
        ..edit(3, "beta")
    };
    let runs = vec![ShellRun {
        started: now - chrono::Duration::seconds(2),
        finished: Some(now + chrono::Duration::seconds(8)),
        ..run(7)
    }];
    let calls = vec![inside, before];
    let facts = Facts {
        path: "src/a.rs",
        calls: &calls,
        runs: &runs,
        after: None,
        changed,
    };
    let state = state(&[3, 7], &[facts]);
    let edits = &state["candidate_sessions"][0]["edit_tool_calls_naming_the_file"];
    assert_eq!(edits[0]["overlaps_change_window"], "yes");
    assert_eq!(edits[0]["ended_seconds_after_change"], -3);
    assert_eq!(edits[1]["overlaps_change_window"], "no");
    assert_eq!(edits[1]["ended_seconds_after_change"], -40);
    let shell = &state["candidate_sessions"][1]["shell_commands_running_in_the_checkout"][0];
    assert_eq!(shell["overlaps_change_window"], "yes");
    assert_eq!(shell["ended_seconds_after_change"], 8);
    for raw in ["at", "ran_from", "ran_to"] {
        assert!(edits[0].get(raw).is_none());
    }
    for raw in ["started", "finished"] {
        assert!(shell.get(raw).is_none());
    }
}

#[test]
fn trim_command_keeps_a_short_command_whole() {
    assert_eq!(
        trim_command("git add src/a.rs", "src/a.rs"),
        "git add src/a.rs"
    );
}

#[test]
fn trim_command_long_command_keeps_the_lines_naming_the_path() {
    let noise = "echo unrelated\n".repeat(60);
    let command = format!("{noise}sed -i s/a/b/ src/a.rs\n{noise}");
    let trimmed = trim_command(&command, "src/a.rs");
    assert_eq!(trimmed, "sed -i s/a/b/ src/a.rs");
}

#[test]
fn trim_command_long_line_is_cut_to_300_chars_around_the_path() {
    let command = format!("{}src/a.rs{}", "x ".repeat(400), " y".repeat(400));
    let trimmed = trim_command(&command, "src/a.rs");
    assert_eq!(trimmed.chars().count(), 300);
    assert!(trimmed.contains("src/a.rs"));
}

#[test]
fn trim_command_long_command_without_the_path_keeps_its_head() {
    let command = "echo unrelated ".repeat(60);
    let trimmed = trim_command(&command, "src/a.rs");
    assert_eq!(trimmed.chars().count(), 300);
    assert!(command.starts_with(&trimmed));
}

#[test]
fn span_covers_an_edit_window_that_starts_before_the_shell_window() {
    let now = Utc::now();
    let edit = Window {
        from: now - chrono::Duration::seconds(29),
        to: now,
    };
    let shell = Window {
        from: now - chrono::Duration::seconds(2),
        to: now + chrono::Duration::seconds(5),
    };
    let both = edit.span(shell);
    assert_eq!(both.from, edit.from);
    assert_eq!(both.to, shell.to);
}

#[test]
fn has_evidence_without_an_edit_or_a_command_naming_the_change_is_false() {
    let runs = vec![run(3), run(7)];
    let facts = Facts {
        path: "src/a.rs",
        calls: &[],
        runs: &runs,
        after: None,
        changed: now_window(),
    };
    assert!(!has_evidence(&[3, 7], &facts));
}

#[test]
fn has_evidence_a_call_that_ended_before_the_change_window_is_no_evidence() {
    let now = Utc::now();
    let changed = Window {
        from: now - chrono::Duration::seconds(10),
        to: now,
    };
    let ended = Some(now - chrono::Duration::seconds(20));
    let before = now - chrono::Duration::seconds(40);
    let calls = [EditCall {
        ran_from: before,
        ran_to: ended,
        ..edit(3, "alpha")
    }];
    let runs = [ShellRun {
        started: before,
        finished: ended,
        names_checkout: true,
        ..run(7)
    }];
    let facts = Facts {
        path: "src/a.rs",
        calls: &calls,
        runs: &runs,
        after: None,
        changed,
    };
    assert!(!has_evidence(&[3, 7], &facts));
    assert!(overlapping(&[3, 7], &facts).is_empty());
}

#[test]
fn overlapping_a_command_still_running_counts_and_a_failed_edit_does_not() {
    let now = Utc::now();
    let changed = Window {
        from: now - chrono::Duration::seconds(10),
        to: now,
    };
    let long_ago = now - chrono::Duration::seconds(600);
    let calls = [EditCall {
        failed: Some(true),
        ..edit(3, "alpha")
    }];
    let runs = [ShellRun {
        started: long_ago,
        names_checkout: true,
        ..run(7)
    }];
    let facts = Facts {
        path: "src/a.rs",
        calls: &calls,
        runs: &runs,
        after: None,
        changed,
    };
    assert_eq!(overlapping(&[3, 7, 9], &facts), [7]);
    assert!(has_evidence(&[7], &facts));
    let shown = state(&[7], &[facts]);
    let shell = &shown["candidate_sessions"][0]["shell_commands_running_in_the_checkout"][0];
    assert_eq!(shell["overlaps_change_window"], "yes");
    assert_eq!(shell["ended_seconds_after_change"], serde_json::Value::Null);
}

#[test]
fn state_of_several_files_gives_the_commands_once_and_each_edit_its_file() {
    let first = [edit(3, "alpha")];
    let second = [edit(7, "beta")];
    let noise = "echo unrelated\n".repeat(60);
    let runs = [ShellRun {
        command: Some(format!("{noise}fmt src/a.rs\n{noise}fmt src/b.rs\n{noise}")),
        ..run(7)
    }];
    let changed = now_window();
    let file = |path, calls| Facts {
        path,
        calls,
        runs: &runs,
        after: None,
        changed,
    };
    let state = state(
        &[3, 7],
        &[file("src/a.rs", &first), file("src/b.rs", &second)],
    );
    assert_eq!(state["changed_files"], json!(["src/a.rs", "src/b.rs"]));
    let sessions = &state["candidate_sessions"];
    let edited = |at: usize| sessions[at]["edit_tool_calls_naming_the_file"][0]["file"].clone();
    assert_eq!(
        (edited(0), edited(1)),
        (json!("src/a.rs"), json!("src/b.rs"))
    );
    let commands = &sessions[1]["shell_commands_running_in_the_checkout"];
    assert_eq!(commands.as_array().map(Vec::len), Some(1));
    assert_eq!(commands[0]["command"], "fmt src/a.rs\nfmt src/b.rs");
}

#[test]
fn has_evidence_an_edit_by_a_candidate_is_true_and_by_a_stranger_is_false() {
    let calls = vec![edit(3, "alpha")];
    let facts = Facts {
        path: "src/a.rs",
        calls: &calls,
        runs: &[],
        after: None,
        changed: now_window(),
    };
    assert!(has_evidence(&[3, 7], &facts));
    assert!(!has_evidence(&[7, 9], &facts));
}

#[test]
fn has_evidence_a_command_naming_the_checkout_or_the_path_is_true() {
    let checkout = vec![ShellRun {
        names_checkout: true,
        ..run(7)
    }];
    let path = vec![ShellRun {
        command: Some("sed -i s/a/b/ src/a.rs".to_owned()),
        ..run(7)
    }];
    for runs in [&checkout, &path] {
        let facts = Facts {
            path: "src/a.rs",
            calls: &[],
            runs,
            after: None,
            changed: now_window(),
        };
        assert!(has_evidence(&[3, 7], &facts));
    }
}
