use chrono::Utc;
use serde_json::json;

use super::*;

#[test]
fn state_reports_each_candidates_edits_and_whether_the_text_is_in_the_file() {
    let calls = vec![edit(3, "alpha"), edit(7, "beta")];
    let runs = vec![ShellRun {
        command: Some("cargo fmt".to_owned()),
        ..run(7)
    }];
    let facts = Facts {
        path: "src/a.rs",
        calls: &calls,
        runs: &runs,
        after: Some("alpha only"),
        changed: now_window(),
    };
    let state = state(&[3, 7], &facts);
    let first = &state["candidate_sessions"][0];
    let second = &state["candidate_sessions"][1];
    assert_eq!(first["id"], "s3");
    assert_eq!(
        first["edits_of_the_file"][0]["its_text_is_in_the_final_file"],
        true
    );
    assert_eq!(
        second["edits_of_the_file"][0]["its_text_is_in_the_final_file"],
        false
    );
    assert_eq!(second["commands_during_the_change"], json!(["cargo fmt"]));
}

#[test]
fn state_with_shell_runs_shows_each_command() {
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
    let state = state(&[3, 7], &facts);
    assert_eq!(
        state["candidate_sessions"][1]["commands_during_the_change"][0],
        "git worktree remove .claude/worktrees/x"
    );
    assert!(state.get("changed_between").is_none());
}

#[test]
fn state_leaves_out_what_ran_outside_the_change_window() {
    let now = Utc::now();
    let changed = Window {
        from: now - chrono::Duration::seconds(10),
        to: now,
    };
    let earlier = (
        now - chrono::Duration::seconds(60),
        Some(now - chrono::Duration::seconds(40)),
    );
    let during = (
        now - chrono::Duration::seconds(5),
        Some(now - chrono::Duration::seconds(3)),
    );
    let calls = [earlier, during].map(|(ran_from, ran_to)| EditCall {
        ran_from,
        ran_to,
        ..edit(3, "alpha")
    });
    let runs =
        [(earlier, "git pull"), (during, "cargo test")].map(|((started, finished), command)| {
            ShellRun {
                started,
                finished,
                command: Some(command.to_owned()),
                ..run(7)
            }
        });
    let facts = Facts {
        path: "src/a.rs",
        calls: &calls,
        runs: &runs,
        after: None,
        changed,
    };
    let state = state(&[3, 7], &facts);
    let sessions = &state["candidate_sessions"];
    assert_eq!(
        sessions[0]["edits_of_the_file"].as_array().map(Vec::len),
        Some(1)
    );
    assert_eq!(
        sessions[1]["commands_during_the_change"],
        json!(["cargo test"])
    );
    assert_eq!(sessions[1]["seen_by_code"], Seen::Nothing.says());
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
        command: Some("sleep 900".to_owned()),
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
    let shown = state(&[7], &facts);
    let commands = &shown["candidate_sessions"][0]["commands_during_the_change"];
    assert_eq!(commands, &json!(["sleep 900"]));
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

#[test]
fn subject_of_a_question_names_the_edits_and_the_commands_it_shows() {
    let calls = [edit(3, "alpha"), edit(4, "beta")];
    let runs = [run(7), run(8)];
    let file = Facts {
        path: "src/a.rs",
        calls: &calls,
        runs: &runs,
        after: None,
        changed: now_window(),
    };
    let sources: Vec<(&str, String)> = subject_of(&[3, 7], 5, &file)
        .trace
        .sources
        .into_iter()
        .map(|source| (source.kind, source.id))
        .collect();
    assert_eq!(
        sources,
        [("tool_use", "30".to_owned()), ("tool_use", "70".to_owned())]
    );
}
