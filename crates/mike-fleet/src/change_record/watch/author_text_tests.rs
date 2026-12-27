use chrono::Utc;

use super::*;

const AFTER: &str =
    "fn kept_from_before() {}\nlet first_new_line = 1;\nlet second_new_line = 2;\n}\n";
const BEFORE: &str = "fn kept_from_before() {}\n}\n";

fn run(session: i64, tool_use: i64, command: &str) -> ShellRun {
    ShellRun {
        session_id: session,
        tool_use_id: tool_use,
        started: Utc::now(),
        finished: None,
        names_checkout: false,
        command: Some(command.to_owned()),
        cwd: None,
    }
}

fn writes(session: i64, tool_use: i64) -> ShellRun {
    run(
        session,
        tool_use,
        "cat >> x <<'E'\nlet first_new_line = 1;\nlet second_new_line = 2;\nE",
    )
}

fn by(session: i64, tool_use: i64) -> Option<Authorship> {
    Some(Authorship::Proven {
        session,
        tool_use_id: tool_use,
        by: Proof::WholeText,
    })
}

#[test]
fn added_lines_are_the_long_lines_the_file_did_not_have() {
    let lines: Vec<&str> = added_lines(Some(BEFORE), AFTER).into_iter().collect();
    assert_eq!(
        lines,
        ["let first_new_line = 1;", "let second_new_line = 2;"]
    );
}

#[test]
fn the_session_whose_command_holds_the_added_lines_wrote_the_file() {
    let runs = [
        run(3, 30, "cat src/x.rs; grep -n first_new src/x.rs"),
        run(7, 70, "ls"),
        writes(7, 71),
    ];
    assert_eq!(proven_by_text(&runs, Some(BEFORE), AFTER), by(7, 71));
}

#[test]
fn two_sessions_with_the_same_lines_prove_nobody() {
    let runs = [writes(3, 30), writes(7, 70)];
    assert_eq!(proven_by_text(&runs, Some(BEFORE), AFTER), None);
}

#[test]
fn a_command_with_less_than_half_of_the_added_lines_proves_nobody() {
    let after = format!("{AFTER}let third_new_line = 3;\nlet fourth_new_line = 4;\n");
    let part = run(7, 70, "echo 'let first_new_line = 1;' >> x");
    assert_eq!(proven_by_text(&[part], Some(BEFORE), &after), None);
}

#[test]
fn a_command_with_most_of_the_added_lines_names_a_session_without_being_the_whole_text() {
    let after = format!("{AFTER}let third_new_line = 3;\n");
    let found = proven_by_text(&[writes(7, 70)], Some(BEFORE), &after);
    let part = Authorship::Proven {
        session: 7,
        tool_use_id: 70,
        by: Proof::CommandText,
    };
    assert_eq!(found, Some(part));
}

#[test]
fn a_change_of_a_few_characters_proves_nobody() {
    let runs = [run(7, 70, "sed -i s/1/version = 2.0/ x")];
    assert_eq!(
        proven_by_text(&runs, Some("a\n"), "a\nversion = 2.0\n"),
        None
    );
}
