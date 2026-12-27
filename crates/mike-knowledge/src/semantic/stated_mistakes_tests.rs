use super::*;

fn used(tool: &str, command: &str) -> Used {
    Used {
        tool: tool.to_owned(),
        command: Some(command.to_owned()),
        path: None,
        failed: Some(false),
    }
}

fn edit(path: &str) -> Used {
    Used {
        tool: "Edit".to_owned(),
        command: None,
        path: Some(path.to_owned()),
        failed: Some(false),
    }
}

fn turn(ended_on: &str, used: Vec<Used>) -> Corrected {
    Corrected {
        ended_on: ended_on.to_owned(),
        wait_backing: Some("none".to_owned()),
        tool_calls: i64::try_from(used.len()).unwrap_or_default(),
        used,
        ..Corrected::default()
    }
}

fn cases() -> Vec<(&'static str, Corrected, &'static str)> {
    let changed = || turn("report", vec![edit("/r/src/main.rs")]);
    let check = || used("Bash", "cargo nextest run -p one");
    vec![
        (
            "You didn't even test it.",
            changed(),
            "claimed-done-without-checking",
        ),
        (
            "you\u{2019}ve not pushed this",
            changed(),
            "work-not-landed",
        ),
        (
            "You stopped again.",
            turn("other", Vec::new()),
            "stalled-on-promise-wait-or-silence",
        ),
        (
            "Stop asking me.",
            turn("handback", Vec::new()),
            "handed-back-actions-or-decisions",
        ),
        (
            "please stop asking me whether to go on",
            turn("handback", Vec::new()),
            "handed-back-actions-or-decisions",
        ),
        (
            "No, you do it",
            turn("question", Vec::new()),
            "handed-back-actions-or-decisions",
        ),
        (
            "stop running the same tests",
            turn("other", vec![check(), check(), check()]),
            "slow-verification-loops",
        ),
        (
            "I never asked you to change main.rs",
            changed(),
            "changed-untouched-things",
        ),
        (
            "don't file an issue, fix it",
            turn("report", vec![used("Bash", "gh issue create -t x")]),
            "filed-instead-of-fixed",
        ),
        (
            "you never read docs/SCHEMA.md",
            changed(),
            "ignored-references-and-required-process",
        ),
    ]
}

#[test]
fn a_mistake_needs_his_statement_and_the_record_of_the_turn() {
    let first_filter = pattern(STATEMENT_FILTER);
    for (words, corrected, expected) in cases() {
        assert_eq!(mistake(words, &corrected), Some(expected), "{words}");
        assert!(
            first_filter.as_ref().is_some_and(|re| re.is_match(words)),
            "the query would leave out: {words}"
        );
        assert_eq!(mistake("carry on with the next one", &corrected), None);
    }
}

#[test]
fn his_statement_alone_proves_nothing_when_the_record_says_otherwise() {
    let tested = Corrected {
        checks: 1,
        ..turn("report", vec![edit("/r/a.rs"), used("Bash", "cargo test")])
    };
    let looked = Corrected {
        looked_after_change: Some(true),
        ..turn("report", vec![edit("/r/a.rs")])
    };
    let half_captured = Corrected {
        tool_calls: 9,
        ..turn("report", vec![edit("/r/a.rs")])
    };
    let delegated = turn("report", vec![edit("/r/a.rs"), used("Agent", "")]);
    for corrected in [tested, looked, half_captured, delegated] {
        assert_eq!(mistake("you didn't test it", &corrected), None);
    }
    let pushed = turn("report", vec![edit("/r/a.rs"), used("Bash", "git push")]);
    assert_eq!(mistake("you did not push it", &pushed), None);
    assert_eq!(
        mistake("you did not merge it", &pushed),
        Some("work-not-landed")
    );
    let backed = Corrected {
        wait_backing: Some("work_item".to_owned()),
        ..turn("promise_or_wait", Vec::new())
    };
    let cut_off = Corrected {
        stopped_by_hand: true,
        ..turn("other", Vec::new())
    };
    let unknown = Corrected {
        wait_backing: None,
        ..turn("other", Vec::new())
    };
    for corrected in [backed, cut_off, unknown] {
        assert_eq!(mistake("you stopped", &corrected), None);
    }
    assert_eq!(mistake("stop asking me", &turn("report", Vec::new())), None);
    let read = turn("report", vec![used("Bash", "cat docs/SCHEMA.md")]);
    assert_eq!(mistake("you never read docs/SCHEMA.md", &read), None);
}

#[test]
fn a_change_he_did_not_ask_for_needs_a_write_to_the_file_he_names() {
    let said = "I didn't ask you to change main.rs";
    let opened = Used {
        tool: "Read".to_owned(),
        ..edit("/r/src/main.rs")
    };
    let refused = Used {
        failed: Some(true),
        ..edit("/r/src/main.rs")
    };
    let no_result = Used {
        failed: None,
        ..edit("/r/src/main.rs")
    };
    for used in [
        vec![edit("/r/src/lib.rs"), opened],
        vec![edit("/r/src/lib.rs"), refused],
        vec![no_result],
        vec![edit("/r/src/not_main.rs")],
        vec![used("Bash", "sed -i s/a/b/ src/main.rs")],
    ] {
        assert_eq!(
            mistake(said, &turn("report", used.clone())),
            None,
            "{used:?}"
        );
    }
    let changed = turn("report", vec![edit("/r/src/main.rs")]);
    assert_eq!(mistake(said, &changed), Some("changed-untouched-things"));
    let in_a_folder = "I never asked you to edit auth/mod.rs";
    for (path, expected) in [
        ("/r/auth/mod.rs", Some("changed-untouched-things")),
        ("auth/mod.rs", Some("changed-untouched-things")),
        ("/r/logging/mod.rs", None),
        ("/r/oauth/mod.rs", None),
    ] {
        let changed = turn("report", vec![edit(path)]);
        assert_eq!(mistake(in_a_folder, &changed), expected, "{path}");
    }
    assert_eq!(mistake("I didn't ask you to change that", &changed), None);
}

#[test]
fn a_write_that_failed_is_no_work_left_undone() {
    let refused = Used {
        failed: Some(true),
        ..edit("/r/src/main.rs")
    };
    let corrected = turn("report", vec![refused]);
    for said in ["you didn't test it", "you never pushed it"] {
        assert_eq!(mistake(said, &corrected), None, "{said}");
    }
}

#[test]
fn a_question_a_condition_a_quote_or_two_mistakes_settle_nothing() {
    let corrected = turn("report", vec![edit("/r/src/main.rs")]);
    for words in [
        "did you test it?",
        "why have you not tested it",
        "you didn't test it?",
        "if you never tested it, say so",
        "I think you didn't test it",
        "the other session said \"you didn't test it\"",
        "<pasted_content id=\"a\">you didn't test it</pasted_content>",
        "you didn't test it and you never pushed it",
        "you stopped the wrong service",
    ] {
        assert_eq!(mistake(words, &corrected), None, "{words}");
    }
    let handed_back = turn("handback", Vec::new());
    for words in [
        "make sure that you do it well",
        "and then you do it again",
        "don't ask me when the tests fail",
        "don't ask me until it is done",
    ] {
        assert_eq!(mistake(words, &handed_back), None, "{words}");
    }
}

#[test]
fn a_correction_is_taken_back_only_in_plain_words_at_the_start() {
    let first_filter = pattern(RETRACTION_FILTER);
    for words in [
        "Sorry, my mistake.",
        "I was wrong, the file is there",
        "ah, I misread it. Carry on",
        "you were right",
        "false alarm",
    ] {
        assert!(takes_it_back(words), "{words}");
        assert!(
            first_filter.as_ref().is_some_and(|re| re.is_match(words)),
            "the query would leave out: {words}"
        );
    }
    for words in [
        "my mistake, I meant port 80",
        "Sorry, my mistake. You still did not run tests",
        "Sorry, my mistake. You did not run the tests",
        "my bad, the test isn't running",
        "false alarm. Fix the other one",
        "I was wrong about the port but the test still fails",
        "was I wrong?",
        "maybe I was wrong",
        "thanks",
        "fix it. My mistake was in the other file",
        "he wrote \"my mistake\"",
    ] {
        assert!(!takes_it_back(words), "{words}");
    }
}
