use super::{Action, Called};

fn bash(command: &str) -> Called<'_> {
    Called {
        tool: "Bash",
        command: Some(command),
    }
}

fn does(span: &str, command: &str) -> bool {
    Action::named_by(span).is_some_and(|action| action.done_by(&bash(command)))
}

#[test]
fn named_by_everyday_or_vague_words_names_no_action() {
    for span in [
        "git log",
        "git status -sb",
        "git push",
        "ps",
        "working",
        "crates/core",
        "--force",
        "OWNER/REPO",
        "curl -s localhost:9989/api/health",
        "Issues.prototype.render",
        "auto.toml",
    ] {
        assert_eq!(Action::named_by(span), None, "{span}");
    }
}

#[test]
fn done_by_a_command_with_every_named_word_and_option_is_true() {
    let span = "tool note <repo> <issue> --step N --kind result";
    assert!(does(
        span,
        "cd /w && /home/a/bin/tool note o/r 7 --step 3 --kind result <<'EOF'\nx\nEOF"
    ));
    assert!(does(span, "tool note o/r 7 --kind=result --step 3"));
    assert!(!does(span, "tool note o/r 7 --step 3 --kind finding"));
    assert!(!does(span, "tool notes o/r 7 --step 3 --kind result"));
}

#[test]
fn done_by_a_command_that_only_quotes_the_action_is_false() {
    let span = "scripts/lint-rust -p <crate>";
    assert!(does(span, "bash ./scripts/lint-rust -p mike"));
    assert!(!does(span, "rg 'scripts/lint-rust -p' docs"));
    assert!(!does(span, "scripts/lint-rust --all"));
}

#[test]
fn done_by_words_after_a_placeholder_must_be_there_too() {
    let span = "work review <item> approve";
    assert!(does(span, "work review a#1 approve"));
    assert!(!does(span, "work review a#1 block 'no test'"));
}

#[test]
fn done_by_a_tool_matches_its_name_behind_any_server() {
    let action = Action::named_by("send_session_message");
    assert_eq!(
        action,
        Some(Action::Tool("send_session_message".to_owned()))
    );
    let call = |tool| Called {
        tool,
        command: None,
    };
    assert!(action.is_some_and(|action| {
        action.done_by(&call("mcp__mike__send_session_message"))
            && !action.done_by(&call("mcp__tether__send_mail"))
    }));
}
