use super::{AFTERWARDS, BEFORE_GIVING, OPENINGS, has_situation};

fn opens(text: &str) -> bool {
    has_situation(text, "temet-work", false)
}

#[test]
fn situation_opening_of_any_listed_word_counts() {
    for words in OPENINGS {
        let text = format!("{words} a release is built, check the packaged binary.");
        assert!(opens(&text), "{text}");
        assert!(opens(&text.to_uppercase()), "{text}");
    }
    for text in [
        "On a release build, check the packaged binary.",
        "Reviewing a pull request: read the plan first. Then the code.",
        "In the temet-work daemon, never block the loop.",
    ] {
        assert!(opens(text), "{text}");
    }
}

#[test]
fn situation_opening_absent_from_a_plain_rule_or_a_date() {
    for text in [
        "Never run cargo clean.",
        "Tell Dawid when a check fails.",
        "Income is counted in pounds.",
        "Naming a toggle is hard. Do this: say what it does.",
        "On 9 Dec 2026 the server moved to omit.",
        "On December 9, the server moved to omit.",
        "As of 3 Dec, releases come from CI.",
        "In 2026 the repository became public.",
        "From 2026-12-01 the old route is gone.",
        "",
    ] {
        assert!(!opens(text), "{text}");
    }
}

#[test]
fn situation_opening_with_the_own_project_reads_what_follows_it() {
    assert!(!opens("In temet-work, work on temet-work only."));
    assert!(!opens("For Temet-Work, keep the docs short."));
    assert!(opens(
        "In temet-work, when a stage ends, record its result."
    ));
    assert!(opens("In mike, work on mike only."));
    assert!(has_situation(
        "In temet-work, work on temet-work only.",
        "",
        false
    ));
}

#[test]
fn situation_opening_of_a_reviews_text_counts_whatever_its_first_word() {
    assert!(has_situation(
        "Release builds: check the packaged binary.",
        "mike",
        true
    ));
    assert!(!has_situation(
        "Release builds: check the packaged binary.",
        "mike",
        false
    ));
}

#[test]
fn situation_is_met_in_the_same_words_before_and_after() {
    let governed = |rule: &str| format!("the action, file or decision the {rule} governs.");
    assert_eq!(
        AFTERWARDS.met(),
        format!("The turn did, or set out to do, {}", governed("memory"))
    );
    assert_eq!(
        AFTERWARDS.not_met(),
        format!("The turn never came near {}", governed("memory"))
    );
    assert_eq!(
        BEFORE_GIVING.met(),
        format!("The task does, or sets out to do, {}", governed("lesson"))
    );
    assert_eq!(
        BEFORE_GIVING.not_met(),
        format!("The task never comes near {}", governed("lesson"))
    );
}
