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
            commands: Vec::new(),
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

#[test]
fn an_order_can_be_missed_only_where_it_is_all_the_lesson_asks_before_one_moment() {
    let can = |text: &str| read(text, &known()).can_be_missed;
    for text in [
        "Before pushing, run `make check`.",
        "Run `make check` before pushing.",
        "Before pushing a branch, run `make check`. It takes a minute.",
    ] {
        assert!(can(text), "{text}");
    }
    for text in [
        "After pushing, run `make check`.",
        "Before pushing, read the diff and run `make check`.",
        "Before pushing, run `make check`. Read the diff first.",
        "Before pushing, run `make check`. You must also ask.",
        "Before pushing, run `make check` on the Mac.",
        "Run `make check` on the Mac before pushing.",
        "Before pushing Rust changes, run `make check`.",
        "Before pushing, never run `make deploy`.",
        "Run `make check` once a day.",
    ] {
        assert!(!can(text), "{text}");
    }
}

#[test]
fn names_are_looked_for_only_with_an_exact_moment_and_when_each_can_be() {
    let names = |text: &str| read(text, &known()).names_pattern();
    assert_eq!(
        names("Before pushing, run `scripts/lint --all`, not `make check`."),
        Some("lint|make".to_owned())
    );
    assert_eq!(
        names("Before pushing, call `mcp__mike__send_session_message`."),
        Some("send_session_message".to_owned())
    );
    assert_eq!(
        names("Before pushing, pass `-q`."),
        None,
        "too short to look for"
    );
    assert_eq!(names("Before pushing, read the diff."), None);
    assert_eq!(names("Run `make check` once a day."), None);
}

#[test]
fn read_a_moment_that_is_the_very_command_the_lesson_orders_gives_no_moment() {
    let of = |text: &str| read(text, &known());
    let apart = of("Before running `harbour berth ready`, run `harbour tide check`.");
    assert!(apart.shows_both());
    assert_eq!(apart.obligations.len(), 1);

    let itself =
        of("Before running `harbour berth ready`, read the log and run `harbour berth ready`.");
    assert_eq!(itself.moment, None);
    assert!(!itself.shows_both());
}
