use super::{Polarity, read};
use crate::lesson_receipts::moment::{Activity, Moment, Vocabulary};

fn known() -> Vocabulary {
    Vocabulary {
        repositories: vec!["ledger-tool".to_owned()],
        tools: ["ask", "send_session_message"].map(str::to_owned).into(),
    }
}

fn found(text: &str) -> Vec<(Polarity, String, bool)> {
    read(text, &known())
        .obligations
        .into_iter()
        .map(|one| (one.polarity, one.action.label(), one.conditional))
        .collect()
}

#[test]
fn read_an_order_with_a_command_requires_it() {
    assert_eq!(
        found("Before you push, run `tool check --all`; it takes a minute."),
        [(Polarity::Require, "tool check --all".to_owned(), false)]
    );
    assert_eq!(
        found("Record the result with `tool note <repo> --kind result` before you end."),
        [(
            Polarity::Require,
            "tool note --kind result".to_owned(),
            true
        )]
    );
    assert_eq!(
        found("For each seat, call send_session_message once."),
        [(Polarity::Require, "send_session_message".to_owned(), false)]
    );
}

#[test]
fn read_a_choice_between_two_commands_requires_one_and_forbids_the_other() {
    assert_eq!(
        found("Use `scripts/cx test`, never `cargo test`."),
        [
            (Polarity::Require, "scripts/cx test".to_owned(), false),
            (Polarity::Forbid, "cargo test".to_owned(), false),
        ]
    );
    assert_eq!(
        found("Never run `tool start --all`."),
        [(Polarity::Forbid, "tool start --all".to_owned(), false)]
    );
}

#[test]
fn read_a_limited_ban_is_marked_conditional() {
    assert_eq!(
        found("Don't run `scripts/install` from a dirty checkout."),
        [(Polarity::Forbid, "scripts/install".to_owned(), true)]
    );
}

#[test]
fn read_a_description_of_a_command_orders_nothing() {
    for text in [
        "`tool check --all` did not find the fault, and the hook runs `scripts/lint` itself.",
        "The service refuses every write, which `daemon::as_client` adds.",
        "Sessions do not run `tool check --all` by themselves.",
        "The file crates/a/send_message.rs holds it.",
    ] {
        assert_eq!(found(text), [], "{text}");
    }
}

#[test]
fn read_the_leading_clause_gives_the_moment() {
    let moment = |text: &str| read(text, &known()).moment;
    assert_eq!(
        moment("Before pushing a branch, read the diff."),
        Some(Moment::Activity {
            any_of: vec![Activity::Push],
            exact: true
        })
    );
    assert_eq!(
        moment("After an `ask` comes back, wait for its answer."),
        Some(Moment::Tools(vec!["ask".to_owned()]))
    );
    assert_eq!(
        moment("In ledger-tool, each entry has one writer."),
        Some(Moment::Repository("ledger-tool".to_owned()))
    );
}

#[test]
fn read_a_clause_that_code_cannot_check_gives_no_moment() {
    for text in [
        "When the operator asks to push, push at once.",
        "Before pushing or reporting a changed picture, look at it.",
        "When a plan is unclear, ask.",
        "Never deploy on a Friday.",
        "When a change adds a column to record_json, keep the old hashes.",
    ] {
        assert_eq!(read(text, &known()).moment, None, "{text}");
    }
}

#[test]
fn read_the_wording_that_lesson_writers_are_asked_for_can_be_checked() {
    assert_eq!(
        found("Before pushing, run `make check`."),
        [(Polarity::Require, "make check".to_owned(), false)]
    );
    assert_eq!(
        found("Never run `make deploy`."),
        [(Polarity::Forbid, "make deploy".to_owned(), false)]
    );
}

#[test]
fn shows_both_only_when_the_text_lets_code_see_either_answer() {
    let both = |text: &str| read(text, &known()).shows_both();
    assert!(both("Before deploying, run `make check`."));
    assert!(both("Before deploying a branch, read the log."));
    assert!(both("Before deploying Rust changes, run `make check`."));
    assert!(
        !both("Run `make check` once a day."),
        "only that it applied"
    );
    assert!(
        !both("Before deploying Rust changes, read the log."),
        "only that it did not"
    );
    assert!(!both("Keep answers short."));
}
